//! Exercise automatic README selection and native Markdown in the Windows plugin browser.
use super::*;
use crate::grid::windows::plugin_manager::{BrowserAction, BrowserHit, Detail};
use nanobug::plugins::package::{Manifest, Readmes, pack_plugin};
use std::io::Read;

fn fixture() -> Result<session::View> {
    let folder = tempfile::tempdir()?;
    let root = folder.path();
    let path = if let Some(path) = std::env::var_os("NANOBUG_README_FIXTURE") {
        std::path::PathBuf::from(path)
    } else {
        fs::write(
            root.join("nanobug-plugin.toml"),
            "name='SQL'\nid='sql'\nversion='0.1.1'\n[engines]\nnanobug='*'\n",
        )?;
        fs::write(root.join("README"), "# English\n\nA plugin.")?;
        fs::write(
            root.join("README_zh"),
            format!("# 说明\n\n{}", "行内代码 `sql`\n\n".repeat(40)),
        )?;
        fs::write(root.join("README_jp"), "# 日本語")?;
        let zip = root.join("plugin.zip");
        pack_plugin(root, None, &zip)?;
        zip
    };
    let mut view = manager_list_view()?;
    let records = Arc::make_mut(&mut view.installed);
    records.truncate(4);
    records.rotate_right(1);
    let release = &mut records[0].release;
    (release.manifest, release.readmes) = preview(&path)?;
    Ok(view)
}

fn preview(path: &Path) -> Result<(Manifest, Readmes)> {
    let mut zip = zip::ZipArchive::new(fs::File::open(path)?)?;
    let mut text = String::new();
    zip.by_name("nanobug-plugin.toml")?
        .read_to_string(&mut text)?;
    let manifest: Manifest = toml::from_str(&text)?;
    let docs = Readmes::preview(path, &manifest.identity(), &manifest.version)
        .context("README preview")?;
    Ok((manifest, docs))
}

#[test]
#[ignore = "requires Windows DirectWrite and DirectX"]
fn plugin_readme_english_fallback_missing_and_localized() -> Result<()> {
    run_workspace(async |handle, cx| {
        let _locale = RestoreLocale(i18n::locale());
        i18n::set_locale(Locale::SimplifiedChinese);
        cx.update(|app| {
            handle.update(app, |ws, window, cx| -> Result<()> {
                let mut view = manager_list_view()?;
                let records = Arc::make_mut(&mut view.installed);
                let folder = tempfile::tempdir()?;
                let root = folder.path();
                fs::write(root.join("README"), "# English only")?;
                for index in [0, 2] {
                    if index == 2 {
                        for name in ["README_zh", "README_jp", "README_fr"] {
                            fs::write(root.join(name), format!("# {name}"))?;
                        }
                    }
                    let release = &mut records[index].release;
                    fs::write(
                        root.join("nanobug-plugin.toml"),
                        toml::to_string(&release.manifest)?,
                    )?;
                    let path = root.join(format!("plugin-{index}.zip"));
                    pack_plugin(root, None, &path)?;
                    release.readmes = preview(&path)?.1;
                }
                ws.plugins.view = Arc::new(view);
                ws.plugins.open = true;
                ws.sync(window, cx);
                press(ws, "3", window, cx)?;
                let area = ws.plugin_manager_area();
                let view = ws.plugin_manager_view();
                ensure!(view.readme_filename().as_deref() == Some("README"));
                ensure!(view.browser_state(area).document);
                ensure!(view.layout_overview(area, ws.metrics, window, cx).is_some());
                ensure!(view.inspector_layer(area).is_none());
                press(ws, "l", window, cx)?;
                ensure!(ws.plugin_manager_view().readme_filename().as_deref() == Some("README"));
                ensure!(ws.plugin_manager_view().browser_state(area).document);
                for key in ["tab", "j", "3"] {
                    press(ws, key, window, cx)?;
                }
                let state = ws.plugin_manager_view().browser_state(area);
                ensure!(!state.document && state.count == 0);
                ensure!(
                    ws.plugin_manager_view()
                        .layout_overview(area, ws.metrics, window, cx)
                        .is_none()
                );
                ensure!(ws.plugin_manager_view().inspector_layer(area).is_some());
                press(ws, "6", window, cx)?;
                ensure!(ws.plugin_manager_view().browser_state(area).count > 0);
                for key in ["3", "tab", "j", "3"] {
                    press(ws, key, window, cx)?;
                }
                let view = ws.plugin_manager_view();
                ensure!(view.readme_filename().as_deref() == Some("README_zh"));
                press(ws, "shift-l", window, cx)?;
                let view = ws.plugin_manager_view();
                ensure!(view.readme_filename().as_deref() == Some("README_zh"));
                ensure!(view.browser_state(area).document);
                let summary = view.plugin_list_layout(area).summary;
                let y = summary.y + 1;
                let x = (summary.x..summary.x + summary.w)
                    .find(|&x| {
                        matches!(
                            view.browser_hit(area, x, y, y as f32),
                            Some(BrowserHit::Action(BrowserAction::Settings))
                        )
                    })
                    .context("summary settings button")?;
                click_manager(ws, (x, y), 1, window, cx)?;
                ensure!(ws.plugins.manager.detail_page == Detail::Settings);
                Ok(())
            })?
        })
    })
}

#[test]
#[ignore = "requires Windows DirectWrite and DirectX"]
fn plugin_wheel_follows_the_pointer_without_leaving_the_filter() -> Result<()> {
    use gpui::{EntityInputHandler, ScrollDelta, ScrollEvent};

    run_workspace(async |handle, app| {
        let _locale = RestoreLocale(i18n::locale());
        i18n::set_locale(Locale::SimplifiedChinese);
        app.update(|app| {
            handle.update(app, |ws, window, cx| -> Result<()> {
                let mut view = fixture()?;
                Arc::make_mut(&mut view.installed)
                    .extend_from_slice(&manager_list_view()?.installed[3..]);
                ws.plugins.view = Arc::new(view);
                ws.plugins.open = true;
                ws.sync(window, cx);
                let area = ws.plugin_manager_area();
                let layout = ws.plugin_manager_view().plugin_list_layout(area);
                let state = ws.plugin_manager_view().browser_state(area);
                ensure!(!layout.compact && state.document && state.count > state.height);
                ensure!(layout.entries.h < ws.plugins.view.installed.len());
                let metrics = ws.metrics;
                let wheel = |x: usize, y: usize, rows: f32| ScrollEvent {
                    position: metrics.at((area.x + x) as f32 + 0.5, (area.y + y) as f32 + 0.5),
                    delta: ScrollDelta::Lines(point(0., -rows)),
                    ..Default::default()
                };
                let left = |rows| wheel(layout.entries.x + 1, layout.entries.y, rows);
                let right = |rows| wheel(layout.detail.x + 2, layout.detail.y + 2, rows);
                let targets = |ws: &Workspace| {
                    (
                        ws.plugins.manager.list_scroll.y().target(),
                        ws.plugins.manager.inspector.scroll.y().target(),
                    )
                };

                press(ws, "/", window, cx)?;
                ensure!(ws.plugin_commit("SQL", window, cx));
                ws.replace_and_mark_text_in_range(None, "cha", Some(3..3), window, cx);
                let caret = ws.plugin_caret();
                ws.scroll(&left(0.5), window, cx);
                ws.scroll(&right(0.5), window, cx);
                ensure!(targets(ws) == (0, 0));
                let field = layout.filter.text_area();
                let mut over_filter = wheel(field.x, field.y, 0.);
                over_filter.delta = ScrollDelta::Pixels(point(px(0.), px(-metrics.lh / 2.)));
                ws.scroll(&over_filter, window, cx);
                ensure!(targets(ws) == (1, 0));
                ws.scroll(&right(0.5), window, cx);
                ensure!(targets(ws) == (1, 1));
                ws.scroll(&left(2.), window, cx);
                ws.scroll(&right(3.), window, cx);
                ensure!(targets(ws) == (3, 4));
                ws.scroll(&left(-100.), window, cx);
                ensure!(targets(ws) == (0, 4));
                ws.scroll(&right(1000.), window, cx);
                let last = state.count - state.height;
                ensure!(targets(ws) == (0, last));
                ws.scroll(&right(1.), window, cx);
                ws.scroll(
                    &wheel(layout.summary.x + 2, layout.summary.y + 1, -1.),
                    window,
                    cx,
                );
                ensure!(targets(ws) == (0, last));
                ws.scroll(&right(-1000.), window, cx);
                ws.scroll(&left(4.), window, cx);
                ensure!(targets(ws) == (4, 0));
                ensure!(
                    ws.plugins.manager.source_selection() == 0
                        && ws.plugins.manager.detail.is_none()
                );
                ensure!(ws.plugin_caret() == caret && ws.accepts_native_text());
                ensure!(
                    ws.plugins
                        .manager
                        .prompt
                        .as_ref()
                        .is_some_and(|input| input.value == "SQL")
                );
                ensure!(!ws.plugins.composition.is_empty() && ws.plugins.manager.search.is_empty());
                press(ws, "escape", window, cx)?;
                press(ws, "home", window, cx)?;
                ensure!(!ws.accepts_native_text() && targets(ws) == (0, 0));
                press(ws, "3", window, cx)?;
                ws.scroll(&left(2.), window, cx);
                ensure!(ws.plugins.manager.detail.is_some() && targets(ws) == (2, 0));
                Ok(())
            })
        })?
    })
}

#[test]
#[ignore = "requires Windows DirectWrite and DirectX"]
fn plugin_multilingual_readme_browser() -> Result<()> {
    run_workspace(async |handle, cx| {
        let _locale = RestoreLocale(i18n::locale());
        i18n::set_locale(Locale::SimplifiedChinese);
        cx.update(|cx| handle.update(cx, |_, window, _| window.resize(size(px(1210.), px(818.)))))?;
        cx.background_executor()
            .timer(Duration::from_millis(90))
            .await;
        let capture = |app: &mut App, name: &str| -> Result<()> {
            if let Some(folder) = std::env::var_os("NANOBUG_PLUGIN_LAYOUT_EVIDENCE") {
                fs::create_dir_all(&folder)?;
                app.update_window(handle.into(), |_, window, app| -> Result<()> {
                    window.draw(app).clear(app);
                    window
                        .render_to_image()?
                        .save(Path::new(&folder).join(name))?;
                    Ok(())
                })??;
            }
            Ok(())
        };
        cx.update(|cx| -> Result<()> {
            handle.update(cx, |ws, window, cx| -> Result<()> {
                ws.plugins.view = Arc::new(fixture()?);
                ws.plugins.open = true;
                ws.sync(window, cx);
                ensure!(ws.plugin_manager_view().readme_filename().as_deref() == Some("README_zh"));
                press(ws, "3", window, cx)?;
                ensure!(ws.plugins.manager.detail.is_some());
                Ok(())
            })??;
            capture(cx, "readme-zh.png")?;
            handle.update(cx, |ws, window, cx| -> Result<()> {
                let area = ws.plugin_manager_area();
                let view = ws.plugin_manager_view();
                let layout = view.plugin_list_layout(area);
                let state = view.browser_state(area);
                ensure!(state.height == layout.detail.h - 2 && state.count > state.height);
                ensure!(view.inspector_layer(area).is_none());
                ensure!(view.layout_overview(area, ws.metrics, window, cx).is_some());
                press(ws, "l", window, cx)?;
                ensure!(!ws.accepts_native_text());
                ensure!(ws.plugin_manager_view().readme_filename().as_deref() == Some("README_zh"));
                ensure!(ws.plugin_manager_view().browser_state(area).document);
                let wheel = |row: usize| gpui::ScrollEvent {
                    position: ws.metrics.at(
                        (area.x + layout.detail.x + 2) as f32 + 0.5,
                        (area.y + row) as f32 + 0.5,
                    ),
                    delta: gpui::ScrollDelta::Lines(point(0., -1.)),
                    ..Default::default()
                };
                let on_summary = wheel(layout.summary.y + 1);
                let on_document = wheel(layout.detail.y + 3);
                ensure!(ws.wheel_plugin_list(&on_summary, window, cx));
                ensure!(ws.plugins.manager.inspector.scroll.y().target() == 0);
                ensure!(ws.wheel_plugin_list(&on_document, window, cx));
                let first = ws.plugins.manager.inspector.scroll.y().target();
                ensure!(first > 0);
                ensure!(ws.wheel_plugin_list(&on_document, window, cx));
                ensure!(ws.plugins.manager.inspector.scroll.y().target() >= first);
                press(ws, "home", window, cx)?;
                press(ws, "pagedown", window, cx)?;
                ensure!(
                    ws.plugins.manager.inspector.scroll.y().target()
                        == state.height.min(state.count.saturating_sub(state.height))
                );
                press(ws, "pageup", window, cx)?;
                ensure!(ws.plugins.manager.inspector.scroll.y().target() == 0);
                press(ws, "end", window, cx)?;
                let last = ws.plugins.manager.inspector.scroll.y().target();
                ensure!(
                    last == state.count - state.height
                        && ws.plugins.manager.list_scroll.y().target() == 0
                );
                press(ws, "j", window, cx)?;
                ensure!(ws.plugins.manager.inspector.scroll.y().target() == last);
                press(ws, "k", window, cx)?;
                ensure!(ws.plugins.manager.inspector.scroll.y().target() == last - 1);
                press(ws, "home", window, cx)?;
                press(ws, "k", window, cx)?;
                ensure!(ws.plugins.manager.inspector.scroll.y().target() == 0);
                press(ws, "l", window, cx)?;
                ensure!(ws.plugin_manager_view().readme_filename().as_deref() == Some("README_zh"));
                press(ws, "4", window, cx)?;
                ensure!(ws.plugins.manager.detail_page == Detail::Rules);
                ensure!(ws.plugin_manager_view().inspector_layer(area).is_some());
                ensure!(
                    ws.plugin_manager_view()
                        .layout_overview(area, ws.metrics, window, cx)
                        .is_none()
                );
                press(ws, "6", window, cx)?;
                ensure!(ws.plugins.manager.detail_page == Detail::Info);
                press(ws, "3", window, cx)?;
                press(ws, "tab", window, cx)?;
                press(ws, "j", window, cx)?;
                ensure!(ws.plugin_manager_view().readme_filename().is_none());
                press(ws, "k", window, cx)?;
                press(ws, "tab", window, cx)?;
                let area = ws.plugin_manager_area();
                let layout = ws.plugin_manager_view().plugin_list_layout(area);
                let y = layout.detail.y + 1;
                let x = layout.detail.x + 3;
                ensure!(matches!(
                    ws.plugin_manager_view().browser_hit(area, x, y, y as f32),
                    Some(BrowserHit::Focus)
                ));
                click_manager(ws, (x, y), 1, window, cx)?;
                ensure!(ws.plugin_manager_view().readme_filename().as_deref() == Some("README_zh"));
                press(ws, "end", window, cx)?;
                i18n::set_locale(Locale::English);
                ws.plugin_refresh(window, cx);
                ensure!(ws.plugin_manager_view().readme_filename().as_deref() == Some("README"));
                ensure!(ws.plugins.manager.inspector.scroll.y().target() == 0);
                Ok(())
            })??;
            capture(cx, "readme-en.png")?;
            handle.update(cx, |ws, window, cx| -> Result<()> {
                press(ws, "s", window, cx)?;
                ensure!(ws.plugins.manager.detail_page == Detail::Settings);
                press(ws, "escape", window, cx)?;
                press(ws, "u", window, cx)?;
                ensure!(ws.plugins.manager.confirm_remove.is_some());
                press(ws, "escape", window, cx)?;
                let release = &ws.plugins.view.installed[0].release;
                let review = session::InstallReview {
                    token: 42,
                    manifest: release.manifest.clone(),
                    readmes: release.readmes.clone(),
                    additional: Default::default(),
                    additional_rule_paths: vec![],
                };
                Arc::make_mut(&mut ws.plugins.view).review = Some(review);
                press(ws, "3", window, cx)?;
                ensure!(ws.plugin_manager_view().reading_review());
                ensure!(ws.plugin_manager_view().readme_filename().as_deref() == Some("README"));
                press(ws, "l", window, cx)?;
                ensure!(ws.plugin_manager_view().reading_review());
                ensure!(ws.plugin_manager_view().readme_filename().as_deref() == Some("README"));
                let area = ws.plugin_manager_area();
                let view = ws.plugin_manager_view();
                let layout = view.plugin_list_layout(area);
                ensure!(!layout.compact);
                let x = (0..area.w)
                    .find(|&x| view.tab_at(area, (x, layout.list.y)).is_some())
                    .context("missing visible source title")?;
                let title = ws.metrics.at(
                    (area.x + x) as f32 + 0.5,
                    (area.y + layout.list.y) as f32 + 0.5,
                );
                ensure!(ws.middle_close_plugin_title(title, window, cx));
                ensure!(
                    !ws.plugin_manager_view().reading_review() && ws.plugins.view.review.is_some(),
                    "middle-clicking the source title must return to the pending review"
                );
                press(ws, "3", window, cx)?;
                ensure!(ws.plugin_manager_view().reading_review());
                i18n::set_locale(Locale::SimplifiedChinese);
                ws.plugin_refresh(window, cx);
                ensure!(ws.plugin_manager_view().readme_filename().as_deref() == Some("README_zh"));
                let mut narrow = area;
                narrow.w = 52;
                let view = ws.plugin_manager_view();
                ensure!(view.plugin_list_layout(narrow).compact);
                ensure!(
                    (0..narrow.w).all(|x| view.tab_at(narrow, (x, 0)).is_none()),
                    "hidden source tabs must not intercept compact README clicks"
                );
                press(ws, "escape", window, cx)?;
                ensure!(
                    !ws.plugin_manager_view().reading_review() && ws.plugins.view.review.is_some()
                );
                Ok(())
            })??;
            Ok(())
        })
    })
}
