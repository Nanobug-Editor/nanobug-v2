//! Coordinate page-sized writes and their inverses across UI and plugin-session owners.

use super::{Workspace, history};
use crate::grid::{
    windows::settings::{Action, Changes, Page, Settings},
    workspace::editor_close::CloseTarget,
};
use gpui::{Context, Window};
use nanobug::file_history::{HistoryUsage, PolicyPreview};
use nanobug::{commands::Failure, i18n};
use std::collections::VecDeque;

/// A button action owns the pending pages until the native or background owner acknowledges them.
struct Transaction {
    action: Action,
    locale: i18n::Locale,
    pending: VecDeque<(Page, Changes)>,
    history: Option<PolicyPreview>,
    undo: Vec<(Page, Changes)>,
    failures: Vec<String>,
}

impl Transaction {
    /// Commit the applied baseline only after success. On the first failure, replace the
    /// remaining work with the inverse of each acknowledged write, in reverse order.
    fn record(
        &mut self,
        form: &mut Settings,
        page: Page,
        changes: Changes,
        result: anyhow::Result<()>,
    ) {
        match result {
            Ok(()) => {
                if self.failures.is_empty() {
                    self.undo
                        .push((page.clone(), form.applied_changes(&page.id, &changes)));
                }
                form.mark_written(&page.id, &changes);
            }
            Err(error) => {
                if self.failures.is_empty() {
                    self.pending = self.undo.drain(..).rev().collect();
                }
                // The history adapter already reported the failure through the workspace toast.
                let notice = if page.id == history::PAGE {
                    String::new()
                } else {
                    format!("{} · {error:#}", page.path.join(" / "))
                };
                self.failures.push(notice);
            }
        }
    }
}

impl Workspace {
    /// Start a single action on this opening of the settings dialog.
    pub(in crate::grid::workspace) fn settings_action(
        &mut self,
        action: Action,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if matches!(action, Action::BrowseExecutable | Action::DetectExecutable) {
            self.executable_setting_action(action, window, cx);
            return;
        }
        let Some(form) = &mut self.settings else {
            return;
        };
        if self.settings_writing {
            return;
        }
        if let Some((pending, preview)) = self.history_settings.pending.take() {
            match action {
                Action::DismissCleanup => {
                    self.close_after_settings = false;
                    form.show_cleanup(None);
                    let reply = self.settings_requests.pop();
                    self.finish_settings_request(Err(Failure::cancelled()));
                    if let Some(reply) = reply {
                        reply.finish(Ok(()));
                    }
                    self.repaint_settings(window, cx);
                }
                Action::AcceptCleanup => {
                    form.show_cleanup(None);
                    self.submit_settings(pending, Some(preview), window, cx);
                }
                _ => {
                    self.history_settings.pending = Some((pending, preview));
                }
            }
            return;
        }
        if matches!(action, Action::AcceptCleanup | Action::DismissCleanup) {
            return;
        }
        if let Some((_, changes)) = form
            .plan(action)
            .into_iter()
            .find(|(p, _)| p.id == history::PAGE)
        {
            self.preview_history_settings(action, &changes, window, cx);
            return;
        }
        self.submit_settings(action, None, window, cx);
    }

    pub(super) fn submit_settings(
        &mut self,
        action: Action,
        history: Option<PolicyPreview>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(form) = &self.settings else {
            return;
        };
        self.settings_writing = true;
        let mut pending = form.plan(action);
        // No compensatable write may follow irreversible collection.
        pending.sort_by_key(|(page, _)| page.id == history::PAGE);
        let transaction = Transaction {
            action,
            locale: i18n::locale(),
            history,
            pending: pending.into(),
            undo: Vec::new(),
            failures: Vec::new(),
        };
        self.continue_settings_write(transaction, window, cx);
    }

    /// Execute synchronous pages immediately and resume on the UI thread after a plugin write.
    fn continue_settings_write(
        &mut self,
        mut tx: Transaction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        while let Some((page, changes)) = tx.pending.pop_front() {
            if tx.failures.is_empty()
                && self
                    .settings_requests
                    .iter()
                    .any(|done| done.is_cancelled())
            {
                tx.pending = tx.undo.drain(..).rev().collect();
                tx.failures.push(String::new());
                continue;
            }
            let result = if page.id == history::PAGE {
                if let Some(preview) = tx.history.take()
                    && let Some(store) = self.file_history.store.clone()
                {
                    let generation = self.settings_generation;
                    let write = cx.background_executor().spawn(async move {
                        store.apply_policy(&preview).map(|report| {
                            (
                                HistoryUsage {
                                    policy: preview.policy().clone(),
                                    used_bytes: report.retained_bytes,
                                },
                                report.deferred_cleanup,
                            )
                        })
                    });
                    self.repaint_settings(window, cx);
                    cx.spawn_in(window, async move |view, cx| {
                        let result = write.await;
                        let _ = cx.update(|window, cx| {
                            view.update(cx, |ws, cx| {
                                if generation != ws.settings_generation {
                                    return;
                                }
                                let Some(form) = &mut ws.settings else {
                                    return;
                                };
                                match result {
                                    Ok((usage, deferred)) => {
                                        form.replace_saved_page(history::page(&usage));
                                        ws.history_settings.usage = Some(usage);
                                        if let Some(reason) = deferred {
                                            ws.show_notice(
                                                crate::grid::render::MessageLevel::Warning,
                                                format!(
                                                    "{} · {reason}",
                                                    i18n::text("file_history.settings_deferred")
                                                ),
                                                window,
                                                cx,
                                            );
                                        }
                                    }
                                    Err(error) => {
                                        tx.record(
                                            form,
                                            page,
                                            changes,
                                            Err(anyhow::anyhow!(i18n::text(
                                                "file_history.settings_stale"
                                            ))),
                                        );
                                        ws.show_notice(
                                            crate::grid::render::MessageLevel::Warning,
                                            format!(
                                                "{} · {error:#}",
                                                i18n::text("file_history.settings_stale")
                                            ),
                                            window,
                                            cx,
                                        );
                                    }
                                }
                                ws.continue_settings_write(tx, window, cx);
                            })
                        });
                    })
                    .detach();
                    return;
                }
                self.show_notice(
                    crate::grid::render::MessageLevel::Warning,
                    i18n::text("file_history.settings_stale").into(),
                    window,
                    cx,
                );
                Err(anyhow::anyhow!(i18n::text("file_history.settings_stale")))
            } else if page.id.starts_with("plugin.") {
                use super::plugins::WriteIntent;
                let intent = if !tx.failures.is_empty() {
                    WriteIntent::Compensate
                } else if tx.action == Action::Cancel {
                    WriteIntent::Cancel
                } else {
                    WriteIntent::Edit
                };
                match self.begin_plugin_write(&page, &changes, intent) {
                    Ok(write) => {
                        self.settings
                            .as_mut()
                            .unwrap()
                            .set_error(i18n::text("settings_io.saving").into());
                        self.repaint_settings(window, cx);
                        cx.spawn_in(window, async move |view, cx| {
                            let result = write.wait().await;
                            let _ = cx.update(|window, cx| {
                                view.update(cx, |workspace, cx| {
                                    let result = result
                                        .map(|finished| workspace.finish_plugin_write(finished));
                                    if let Some(form) = &mut workspace.settings {
                                        tx.record(form, page, changes, result);
                                        workspace.continue_settings_write(tx, window, cx);
                                    }
                                })
                            });
                        })
                        .detach();
                        return;
                    }
                    Err(error) => Err(error),
                }
            } else if page.id.starts_with("core.cursor.") {
                self.write_cursor_settings(&page, &changes, window, cx)
            } else {
                self.write_core_settings(&page, &changes, window, cx)
            };
            tx.record(self.settings.as_mut().unwrap(), page, changes, result);
        }
        self.settings_writing = false;
        let quit = std::mem::take(&mut self.close_after_settings);
        let result = if tx.failures.is_empty() {
            Ok(())
        } else {
            Err(Failure::failed("settings_write_failed"))
        };
        if tx.failures.is_empty() && tx.action != Action::Apply {
            self.settings_tree_width = self.settings.take().and_then(|s| s.preferred_tree_width());
            self.pane_resize = None;
            self.plugins.settings_sources.clear();
            if quit {
                self.request_close(CloseTarget::Quit, window, cx);
            }
        } else {
            if tx
                .undo
                .iter()
                .any(|(p, _)| p.id.starts_with("core.highlight."))
            {
                let pages = self.highlight_settings_pages();
                self.settings
                    .as_mut()
                    .unwrap()
                    .refresh_highlight_pages(pages);
            }
            if tx.locale != i18n::locale() {
                self.relabel_settings();
            }
            self.settings
                .as_mut()
                .unwrap()
                .set_error(tx.failures.join(" · "));
        }
        self.sync(window, cx);
        self.finish_settings_request(result);
    }

    /// Refresh translated paths, choices and captions without taking a second opening snapshot.
    fn relabel_settings(&mut self) {
        let mut pages = self
            .settings
            .as_ref()
            .unwrap()
            .pages()
            .filter(|page| page.id.starts_with("plugin."))
            .cloned()
            .collect::<Vec<_>>();
        self.localized_plugin_settings_pages(&mut pages);
        if let Ok(core) = self.core_settings_pages() {
            pages.extend(core);
        }
        pages.extend(self.cursor_settings_pages());
        if let Some(usage) = &self.history_settings.usage {
            pages.push(history::page(usage));
        }
        self.settings.as_mut().unwrap().relabel(pages);
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use crate::grid::workspace::native_test;
    use anyhow::{Context as _, Result, ensure};
    use nanobug::plugins::session::Options;
    use serde_json::json;
    use std::fs;

    #[test]
    #[ignore = "opens a native Windows workspace"]
    fn native_popup_feather_preferences_round_trip_and_restore() -> Result<()> {
        use crate::ui::theme::AppearanceSettings;
        let temp = tempfile::tempdir()?;
        let path = temp.path().join("settings.toml");
        fs::write(&path, "[ui]\nzoom = 100\n")?;
        let prefs = path.clone();
        let options = Options::take(&mut vec!["--no-plugins".into()], temp.path())?;
        native_test::run_async(
            temp.path().to_owned(),
            options,
            move |workspace| {
                workspace.appearance_settings_path = Some(prefs);
            },
            async move |handle, app| {
                let _keep = temp;
                handle.update(app, |workspace, window, cx| -> Result<()> {
                    workspace.open_settings(window, cx);
                    let form = workspace
                        .settings
                        .as_ref()
                        .context("settings did not open")?;
                    let page = |key: &str| {
                        form.pages()
                            .find(|p| p.id == key)
                            .cloned()
                            .context("missing feather page")
                    };
                    let toast = page("core.appearance.toast_feather")?;
                    let motion = page("core.appearance.motion")?;
                    ensure!(page("core.appearance.popup_feather")?.fields.len() == 4);
                    ensure!(page("core.appearance.hint_feather")?.fields.len() == 4);
                    for reduced in [true, false] {
                        workspace.write_core_settings(
                            &motion,
                            &[("reduce_motion".into(), json!(reduced))],
                            window,
                            cx,
                        )?;
                        ensure!(cx.reduce_motion() == reduced);
                        ensure!(AppearanceSettings::load(&path)?.reduce_motion == reduced);
                    }
                    let original = workspace.appearance.feathers;
                    workspace.write_core_settings(
                        &toast,
                        &[
                            ("toast_feather_top".into(), json!(false)),
                            ("toast_feather_left".into(), json!(false)),
                        ],
                        window,
                        cx,
                    )?;
                    let saved = AppearanceSettings::load(&path)?.feathers;
                    ensure!(saved == workspace.appearance.feathers);
                    ensure!(!saved.toast.top && !saved.toast.left);
                    ensure!(saved.popup == original.popup && saved.hint == original.hint);
                    workspace.write_core_settings(
                        &toast,
                        &[
                            ("toast_feather_top".into(), json!(true)),
                            ("toast_feather_left".into(), json!(true)),
                        ],
                        window,
                        cx,
                    )?;
                    ensure!(AppearanceSettings::load(&path)?.feathers == original);
                    ensure!(fs::read_to_string(&path)?.contains("zoom = 100"));
                    Ok(())
                })?
            },
        )
    }

    /// If a later owner's file becomes unwritable, undo earlier pages and leave the dialog usable.
    #[test]
    #[ignore = "opens a native Windows workspace"]
    fn native_settings_confirm_compensates_an_earlier_page() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let project = temp.path().join("project");
        fs::create_dir(&project)?;
        let vim_path = temp.path().join("vim-settings.toml");
        fs::write(&vim_path, "[unrelated]\nkeep = true\n")?;
        let path_for_workspace = vim_path.clone();
        let options = Options::take(&mut vec!["--no-plugins".into()], temp.path())?;
        native_test::run_async(
            project,
            options,
            move |workspace| {
                workspace.vim_settings_path = Some(path_for_workspace);
            },
            async move |handle, app| {
                handle.update(app, |workspace, window, cx| -> Result<()> {
                    workspace.open_settings(window, cx);
                    let form = workspace
                        .settings
                        .as_ref()
                        .context("settings did not open")?;
                    let page = |id: &str| {
                        form.pages()
                            .find(|p| p.id == id)
                            .cloned()
                            .context("missing page")
                    };
                    let indentation = page("core.vim.indent")?;
                    let fonts = page("core.appearance.font")?;
                    // A directory at the file location fails on every supported Windows filesystem.
                    workspace.appearance_settings_path = Some(temp.path().to_owned());
                    let transaction = Transaction {
                        action: Action::Confirm,
                        history: None,
                        locale: i18n::locale(),
                        pending: [
                            (indentation, vec![("shiftwidth".into(), json!(7))]),
                            (fonts, vec![("font_size".into(), json!(20))]),
                        ]
                        .into(),
                        undo: Vec::new(),
                        failures: Vec::new(),
                    };
                    workspace.settings_writing = true;
                    workspace.continue_settings_write(transaction, window, cx);
                    ensure!(!workspace.settings_writing && workspace.settings.is_some());
                    let disk: toml::Value = toml::from_str(&fs::read_to_string(&vim_path)?)?;
                    ensure!(
                        disk.get("vim").is_none()
                            && disk["unrelated"]["keep"].as_bool() == Some(true)
                    );
                    let live = workspace
                        .core_settings_pages()?
                        .into_iter()
                        .find(|p| p.id == "core.vim.indent")
                        .unwrap();
                    ensure!(
                        live.fields
                            .iter()
                            .any(|f| f.id == "shiftwidth" && f.value == json!(4))
                    );
                    workspace.settings_action(Action::Cancel, window, cx);
                    ensure!(workspace.settings.is_none());
                    Ok(())
                })??;
                Ok(())
            },
        )
    }
}
