//! Verify the colors of the shaped README, including changes to the active provider.
use super::*;
use crate::{
    grid::windows::plugin_manager::rows::Target,
    ui::theme::{ThemeComponent, style, syntax_color},
};
use nanobug::plugins::package::InstallStore;
use nanobug_plugin_sdk::language::SyntaxKind;
use std::{path::PathBuf, time::Instant};

#[test]
#[ignore = "requires Windows DirectWrite/DirectX and the Rust and SQL plugin ZIPs"]
fn native_plugin_readme_fence_colors() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let project = temp.path().join("workspace");
    fs::create_dir(&project)?;
    let profile = temp.path().join("profile");
    let store = InstallStore::new(profile.clone());
    let install = |key: &'static str| -> Result<String> {
        let zip = PathBuf::from(std::env::var_os(key).context(key)?);
        let prepared = store.prepare(&zip)?;
        let grants = prepared.release.manifest.permissions.clone();
        Ok(store
            .install(prepared, &grants)?
            .release
            .manifest
            .identity()
            .namespace())
    };
    let rust = install("NANOBUG_RUST_PLUGIN_ZIP")?;
    let sql = install("NANOBUG_SQL_PLUGIN_ZIP")?;
    let options = session::Options::take(
        &mut vec!["--plugin-profile".into(), profile.into_os_string()],
        &project,
    )?;
    native_test::run_async_visible(
        project,
        options,
        |_| {},
        async move |handle, app| {
            let _keep = temp;
            let _restore = RestoreLocale(i18n::locale());
            i18n::set_locale(Locale::SimplifiedChinese);
            app.update(|app| {
                handle.update(app, |_, window, _| window.resize(size(px(1210.), px(818.))))
            })?;
            let deadline = Instant::now() + Duration::from_secs(30);
            while !app
                .update(|app| handle.update(app, |ws, _, _| ws.plugins.view.installed.len() == 2))?
            {
                ensure!(Instant::now() < deadline, "waiting for installed packages");
                app.background_executor()
                    .timer(Duration::from_millis(30))
                    .await;
            }
            app.update(|app| {
                handle.update(app, |ws, window, cx| -> Result<()> {
                    ws.open_plugin_manager(window, cx);
                    // Change rows before the first provider can reply.
                    for namespace in [&sql, &rust, &sql] {
                        let view = ws.plugin_manager_view();
                        let rows = view.source_rows();
                        let selected = (0..rows.len()).find(
                            |&i| matches!(&rows[i].target, Target::Details(id) if id == namespace),
                        );
                        ws.plugins.manager.selection = selected.context("installed row")?;
                        ws.plugin_refresh(window, cx);
                    }
                    press(ws, "3", window, cx)
                })
            })??;
            check_colors(handle, app, "README_zh", "SELECT o.id", true).await?;
            capture(handle, app, "sql-zh.png")?;

            // SQL has no built-in grammar. Disabling the provider must remove just its colors,
            // even though both the selected package and its README bytes are unchanged.
            for enabled in [false, true] {
                app.update(|app| {
                    handle.update(app, |ws, _, _| {
                        ws.plugins
                            .session
                            .as_ref()
                            .unwrap()
                            .send(session::Action::SetEnabled(sql.clone(), enabled))
                    })
                })??;
                check_colors(handle, app, "README_zh", "SELECT o.id", enabled).await?;
            }
            app.update(|app| {
                handle.update(app, |ws, window, cx| -> Result<()> {
                    i18n::set_locale(Locale::English);
                    ws.plugin_refresh(window, cx);
                    ensure!(ws.plugins.readme_syntax.colors().is_none());
                    Ok(())
                })
            })??;
            check_colors(handle, app, "README", "SELECT o.id", true).await?;
            app.update(|app| {
                handle.update(app, |ws, window, cx| -> Result<()> {
                    press(ws, "tab", window, cx)?;
                    let key = if ws.plugins.manager.selection == 0 {
                        "j"
                    } else {
                        "k"
                    };
                    press(ws, key, window, cx)?;
                    press(ws, "3", window, cx)?;
                    ensure!(ws.plugins.readme_syntax.colors().is_none());
                    Ok(())
                })
            })??;
            check_colors(handle, app, "README", "let label", true).await?;
            app.update(|app| {
                handle.update(app, |ws, window, cx| -> Result<()> {
                    for _ in 0..10 {
                        press(ws, "j", window, cx)?;
                    }
                    Ok(())
                })
            })??;
            app.background_executor()
                .timer(Duration::from_millis(350))
                .await;
            capture(handle, app, "rust-en.png")
        },
    )
}

async fn check_colors(
    handle: WindowHandle<Workspace>,
    app: &mut AsyncApp,
    filename: &str,
    keyword: &str,
    enabled: bool,
) -> Result<()> {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let ready = app.update(|app| {
            handle.update(app, |ws, window, cx| -> Result<bool> {
                let view = ws.plugin_manager_view();
                ensure!(view.readme_filename().as_deref() == Some(filename));
                let namespace = view.browser_namespace().context("selected plugin")?;
                if !ws.plugins.view.installed.iter().any(|r| {
                    r.release.manifest.identity().namespace() == namespace && r.enabled == enabled
                }) {
                    return Ok(false);
                }
                let Some((source, syntax)) = ws.plugins.readme_syntax.colors() else {
                    return Ok(false);
                };
                let area = ws.plugin_manager_area();
                ensure!(Arc::ptr_eq(
                    source,
                    &view.readme_syntax_source(area).context("fenced README")?
                ));
                let offset = source
                    .find(keyword)
                    .context("keyword in current translation")?;
                let layer = view
                    .layout_overview(area, ws.metrics, window, cx)
                    .context("README layout")?;
                let theme = style(cx).for_component(ThemeComponent::Editor);
                let color = |kind| Some(gpui::rgb(theme.foreground(syntax_color(kind))).into());
                let has_keyword = syntax
                    .highlights
                    .iter()
                    .any(|span| span.kind == SyntaxKind::Keyword && span.range.start == offset);
                ensure!(
                    has_keyword == enabled,
                    "{keyword} spans at {offset} with enabled={enabled}: {:?}",
                    syntax
                        .highlights
                        .iter()
                        .filter(|span| span.range.start <= offset && offset < span.range.end)
                        .collect::<Vec<_>>()
                );
                let ink = layer.foreground_of(keyword).context("shaped code")?;
                ensure!(
                    (Some(ink) == color(SyntaxKind::Keyword)) == enabled,
                    "{keyword} ink {ink:?}"
                );
                if keyword == "let label" {
                    ensure!(layer.foreground_of("\"Nanobug\"") == color(SyntaxKind::String));
                }
                let session = ws.plugins.session.as_ref().unwrap().view();
                ensure!(session.language_servers.is_empty() && session.background_tools.is_empty());
                Ok(true)
            })
        })??;
        if ready {
            return Ok(());
        }
        ensure!(
            Instant::now() < deadline,
            "waiting for {filename} {keyword} with enabled={enabled}"
        );
        app.background_executor()
            .timer(Duration::from_millis(30))
            .await;
    }
}

fn capture(handle: WindowHandle<Workspace>, app: &mut AsyncApp, name: &str) -> Result<()> {
    if let Some(folder) = std::env::var_os("NANOBUG_PLUGIN_LAYOUT_EVIDENCE") {
        fs::create_dir_all(&folder)?;
        app.update(|app| {
            app.update_window(handle.into(), |_, window, app| -> Result<()> {
                window.draw(app).clear(app);
                window
                    .render_to_image()?
                    .save(Path::new(&folder).join(name))?;
                Ok(())
            })
        })??;
    }
    Ok(())
}
