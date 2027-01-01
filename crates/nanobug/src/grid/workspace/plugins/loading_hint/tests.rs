//! Loading rows, bounded placement and passive native rendering.

use super::*;
use gpui::{FontId, NoopTextSystem};
use nanobug::plugins::session::{Key, LanguageServerStatus};
use nanobug_plugin_sdk::Instance;
use std::sync::Arc;

/// Build `count` distinct loading modules owned by `project` without a supervisor.
fn loading_view(project: u64, count: usize) -> View {
    let names = [
        "rust-analyzer",
        "typescript-language-server",
        "pyright",
        "clangd",
        "gopls",
        "jdtls",
        "lua-language-server",
    ];
    View {
        language_server_loading: names
            .into_iter()
            .take(count)
            .enumerate()
            .map(|(index, name)| {
                (
                    Key {
                        namespace: "loading-test".into(),
                        instance: Instance {
                            project,
                            module: format!("server-{index}"),
                        },
                    },
                    LanguageServerStatus {
                        document: None,
                        name: name.to_owned(),
                        phase: if index % 2 == 0 {
                            LanguageServerPhase::Starting
                        } else {
                            LanguageServerPhase::Indexing
                        },
                    },
                )
            })
            .collect(),
        ..View::default()
    }
}

/// A different project and completed/failed services never enter the visible loading list.
#[test]
fn language_loading_rows_filter_project_and_finished_phases() {
    let mut view = loading_view(7, 4);
    view.language_server_loading
        .extend(loading_view(8, 1).language_server_loading);
    for (index, phase) in [
        (2, LanguageServerPhase::Ready),
        (3, LanguageServerPhase::Failed),
    ] {
        let status = view
            .language_server_loading
            .iter_mut()
            .find(|(key, _)| {
                key.instance.project == 7 && key.instance.module == format!("server-{index}")
            })
            .unwrap()
            .1;
        status.phase = phase;
    }
    assert_eq!(
        loading_rows(&view, 7),
        [
            ("rust-analyzer", LanguageServerPhase::Starting),
            ("typescript-language-server", LanguageServerPhase::Indexing),
        ]
    );
    assert_eq!(loading_rows(&view, 8).len(), 1);
    assert!(loading_rows(&view, 9).is_empty());
}

/// The lower-right hint has at most six body rows and fits small nonzero-origin viewports.
#[test]
fn language_loading_geometry_caps_six_rows_and_fits_narrow_windows() {
    let spacing = TextSpacing::new(Arc::new(NoopTextSystem::new()), FontId(0), 16., 9.);
    let view = loading_view(7, 7);
    let rows = loading_rows(&view, 7);
    let viewport = Rect {
        x: 5,
        y: 3,
        w: 100,
        h: 24,
    };
    let area = hint_area(viewport, &rows, &spacing).unwrap();
    assert_eq!(area.h, 8);
    assert_eq!(area.x + area.w, viewport.x + viewport.w);
    assert_eq!(area.y + area.h, viewport.y + viewport.h);
    assert!((MIN_COLUMNS..=MAX_COLUMNS).contains(&area.w));
    let one = hint_area(viewport, &rows[..1], &spacing).unwrap();
    assert_eq!(one.h, 3);
    let narrow = Rect {
        x: 5,
        y: 3,
        w: 9,
        h: 4,
    };
    assert_eq!(hint_area(narrow, &rows, &spacing), Some(narrow));
    assert!(hint_area(viewport, &[], &spacing).is_none());
    assert!(hint_area(Rect { w: 3, ..viewport }, &rows, &spacing).is_none());
    assert!(hint_area(Rect { h: 2, ..viewport }, &rows, &spacing).is_none());
}

/// Restore the process locale after native assertions and image capture, including failures.
#[cfg(windows)]
struct RestoreLocale(i18n::Locale);

#[cfg(windows)]
impl Drop for RestoreLocale {
    fn drop(&mut self) {
        i18n::set_locale(self.0);
    }
}

/// Loading renders independently of input focus and disappears as soon as every service is Ready.
#[cfg(windows)]
#[test]
#[ignore = "requires Windows native rendering and serialized locale changes"]
fn native_language_loading_hint_is_passive_and_closes_when_ready() -> anyhow::Result<()> {
    use crate::grid::workspace::{layout::Focus, native_test};
    use anyhow::{Context as _, ensure};
    use gpui::{AppContext, KeyDownEvent, Keystroke, px, size};
    use nanobug::{i18n::Locale, plugins::session::Options, vim::Mode};
    use std::time::Duration;

    let temporary = tempfile::tempdir()?;
    let source = temporary.path().join("notes.txt");
    std::fs::write(
        &source,
        // A solid field of glyphs makes the title's feather visible in the native capture.
        format!(
            "Language services load while editing stays available.\n{}",
            ("█".repeat(100) + "\n").repeat(50)
        ),
    )?;
    let options = Options::take(&mut vec!["--no-plugins".into()], temporary.path())?;
    let output = std::path::Path::new(env!("NANOBUG_WORKSPACE_DIR")).join("test-output");
    std::fs::create_dir_all(&output)?;
    native_test::run_async(
        temporary.path().to_owned(),
        options,
        |workspace| workspace.plugins.options = None,
        async move |handle, app| {
            let _keep_project = temporary;
            let _locale = RestoreLocale(i18n::locale());
            app.update_window(handle.into(), |_, window, _| {
                window.resize(size(px(960.), px(640.)))
            })?;
            app.background_executor()
                .timer(Duration::from_millis(40))
                .await;
            app.update(|app| {
                handle.update(app, |workspace, window, cx| {
                    workspace.open(source, window, cx);
                    workspace.projects.active_mut().focus_pane(Focus::Editor);
                    workspace.sync(window, cx);
                })
            })?;
            app.background_executor()
                .timer(Duration::from_millis(180))
                .await;

            for (count, locale, filename) in [
                (1, Locale::English, "language-loading-one.png"),
                (7, Locale::SimplifiedChinese, "language-loading-six.png"),
            ] {
                i18n::set_locale(locale);
                let (x_range, y_range) = app.update(|app| {
                    handle.update(app, |workspace, window, cx| -> anyhow::Result<_> {
                        ensure!(
                            window.viewport_size().width > px(800.)
                                && window.viewport_size().height > px(400.),
                            "native client geometry is ready"
                        );
                        let scope = workspace.projects.active().plugin_scope;
                        workspace.plugins.view = Arc::new(loading_view(scope, count));
                        if count > 1 {
                            workspace.projects.active_mut().focus_pane(Focus::Manager);
                        }
                        let focus = workspace.projects.active().focus;
                        let area = workspace
                            .language_loading_hint_area()
                            .context("visible loading hint")?;
                        let viewport = workspace.corner_hint_viewport().0;
                        ensure!(
                            area.x + area.w == viewport.x + viewport.w
                                && area.y + area.h == viewport.y + viewport.h,
                            "loading hint belongs to the body's lower-right corner"
                        );
                        ensure!(area.h == if count == 1 { 3 } else { 8 });
                        let mask = workspace.prepare_loading_hint(area, window, cx);
                        ensure!(mask.bounds.top() > area.pixels(workspace.metrics).top());
                        let line =
                            area.pixels(workspace.metrics).top() + px(workspace.metrics.lh * 0.5);
                        ensure!(mask.bounds.top() < line, "missing heading for {locale:?}");
                        let panel = workspace.plugins.loading_panel.read(cx);
                        ensure!(
                            panel
                                .row_labels(0)
                                .iter()
                                .any(|label| label == i18n::text("editor.language_loading_title"))
                        );
                        let rows = (1..area.h - 1)
                            .map(|row| panel.row_labels(row))
                            .collect::<Vec<_>>();
                        ensure!(rows.iter().all(|labels| !labels.is_empty()));
                        if count == 1 {
                            let expected = format!(
                                "rust-analyzer · {}",
                                language_server_label(LanguageServerPhase::Starting).0
                            );
                            ensure!(rows[0].contains(&expected), "one loading row: {:?}", rows);
                        } else {
                            ensure!(rows.len() == 6);
                            let expected =
                                i18n::format("editor.language_loading_more", &[("count", &2)]);
                            ensure!(
                                rows[5].contains(&expected),
                                "five entries and a two-service summary: {:?}",
                                rows
                            );
                        }
                        ensure!(
                            workspace.projects.active().focus == focus && !workspace.modal_open(),
                            "painting the passive hint must not change focus or enter a modal state"
                        );
                        if count == 1 {
                            let before = workspace.projects.active().editor.vim().doc.cursor;
                            workspace.key_down(
                                &KeyDownEvent {
                                    keystroke: Keystroke::parse("l")?,
                                    is_held: false,
                                    prefer_character_input: false,
                                },
                                window,
                                cx,
                            );
                            ensure!(
                                workspace.projects.active().editor.vim().doc.cursor == before + 1
                                    && workspace.projects.active().editor.vim().mode
                                        == Mode::Normal,
                                "normal-mode keys must still reach the editor"
                            );
                        } else {
                            ensure!(
                                workspace.projects.active().focus == Focus::Manager
                                    && workspace.language_loading_hint_area().is_some(),
                                "Explorer focus must keep project loading visible"
                            );
                        }
                        cx.notify();
                        let device =
                            |p: gpui::Pixels| (f32::from(p) * window.scale_factor()).round() as u32;
                        Ok((
                            device(mask.bounds.left() - px(workspace.metrics.cw * 0.5))
                                ..device(mask.bounds.left()),
                            // Sample the straight side beyond the rounded title corner.
                            device(mask.bounds.top() + px(10.))
                                ..device(mask.bounds.bottom() - px(10.)),
                        ))
                    })?
                })?;
                // Measure only after the entrance animation settles.
                app.update_window(handle.into(), |_, window, cx| window.draw(cx).clear(cx))?;
                app.background_executor()
                    .timer(Duration::from_millis(160))
                    .await;
                let frame = app.update_window(handle.into(), |_, window, cx| {
                    window.draw(cx).clear(cx);
                    window.render_to_image()
                })??;
                frame.save(output.join(filename))?;
                // Solid glyphs remain intact up to the half-column gutter.
                let mut rows = 0;
                for y in y_range {
                    if frame.get_pixel(x_range.start - 1, y)[0] < 160 {
                        continue;
                    }
                    rows += 1;
                    for x in x_range.start + 1..x_range.end - 2 {
                        ensure!(
                            frame.get_pixel(x, y)[0] < 110,
                            "ink inside the {locale:?} gutter at {x},{y}"
                        );
                    }
                }
                ensure!(rows > 0, "missing solid block glyph");
            }
            app.update(|app| {
                handle.update(app, |workspace, window, cx| {
                    workspace.projects.active_mut().focus_pane(Focus::Editor);
                    workspace.sync(window, cx);
                    workspace.key_down(
                        &KeyDownEvent {
                            keystroke: Keystroke::parse("space").unwrap(),
                            is_held: false,
                            prefer_character_input: false,
                        },
                        window,
                        cx,
                    );
                })
            })?;
            app.background_executor()
                .timer(Duration::from_millis(220))
                .await;
            app.update(|app| {
                handle.update(app, |workspace, _, cx| -> anyhow::Result<()> {
                    ensure!(workspace.sequence_hint_area().is_some());
                    ensure!(workspace.language_loading_hint_area().is_none());
                    workspace.dismiss_sequence_hint(cx);
                    ensure!(workspace.language_loading_hint_area().is_some());
                    workspace.projects.active_mut().focus_pane(Focus::Manager);
                    Ok(())
                })?
            })?;
            app.update(|app| {
                handle.update(app, |workspace, _, cx| -> anyhow::Result<()> {
                    for status in Arc::make_mut(&mut workspace.plugins.view)
                        .language_server_loading
                        .values_mut()
                    {
                        status.phase = LanguageServerPhase::Ready;
                    }
                    ensure!(
                        workspace.language_loading_hint_area().is_none(),
                        "Ready closes the loading hint immediately"
                    );
                    ensure!(workspace.projects.active().focus == Focus::Manager);
                    cx.notify();
                    Ok(())
                })?
            })?;
            Ok(())
        },
    )
}
