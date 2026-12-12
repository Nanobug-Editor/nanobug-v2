//! Verify the live Info disclosure and the cross-plugin menu in the real window.
use super::*;
use crate::grid::windows::plugin_manager::{BrowserAction, BrowserHit, Detail, rows::Target};
use nanobug::plugins::package::Installed;
use serde_json::json;

fn plugin(id: &str) -> Result<Installed> {
    Ok(serde_json::from_value(json!({
        "release": {
            "manifest": {
                "name": id, "id": id, "version": "1.0.0",
                "engines": {"nanobug": "*"}, "description": "Package description",
                "modules": [{"id":"document"}, {"id":"tools"}],
                "commands": [
                    {"id": "inspect", "module": "document", "title": "Inspect project"},
                    {"id": "pending", "module": "tools", "title": "Unavailable"}
                ]
            },
            "digest": id, "files": {}, "source": "fixture.zip"
        },
        "grants": [], "enabled": true
    }))?)
}

fn setup(
    ws: &mut Workspace,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> Result<session::Key> {
    let installed = vec![plugin("alpha")?, plugin("beta")?];
    let active = ws.projects.active().plugin_scope;
    let keys: Vec<_> = installed
        .iter()
        .map(|r| session::Key {
            namespace: r.release.manifest.identity().namespace(),
            instance: Instance {
                project: active,
                module: "document".into(),
            },
        })
        .collect();
    ws.plugins.view = Arc::new(session::View {
        installed: Arc::new(installed),
        modules: keys
            .iter()
            .cloned()
            .map(|key| (key, session::State::Ready))
            .collect(),
        ..Default::default()
    });
    ws.plugins.active = Some(active);
    ws.plugins.projects = vec![session::Project {
        id: active,
        root: "C:/workspace".into(),
        document: None,
        open_documents: vec![],
    }];
    ws.plugins.open = true;
    ws.sync(window, cx);
    press(ws, "6", window, cx)?;
    ensure!(ws.plugins.manager.detail_page == Detail::Info);
    Ok(keys[0].clone())
}

fn capture(handle: WindowHandle<Workspace>, app: &mut AsyncApp, name: &str) -> Result<()> {
    if let Some(path) = std::env::var_os("NANOBUG_PLUGIN_I18N_EVIDENCE") {
        fs::create_dir_all(&path)?;
        app.update(|app| {
            app.update_window(handle.into(), |_, window, cx| -> Result<()> {
                window.draw(cx).clear(cx);
                window
                    .render_to_image()?
                    .save(Path::new(&path).join(name))?;
                Ok(())
            })
        })??;
    }
    Ok(())
}

fn verify_faults(
    ws: &mut Workspace,
    window: &mut Window,
    cx: &mut Context<Workspace>,
    key: &session::Key,
) -> Result<()> {
    let area = ws.plugin_manager_area();
    let layout = ws.plugin_manager_view().plugin_list_layout(area);
    let header = (layout.detail.x + 2, layout.detail.y + 1);
    let count = ws.plugin_manager_view().rows().len();
    ensure!(matches!(
        ws.plugin_manager_view().rows()[0].target,
        Target::ToggleModules
    ));
    click_manager(ws, header, 1, window, cx)?;
    ensure!(ws.plugin_manager_view().rows().len() == count + 2);
    press(ws, "enter", window, cx)?;
    ensure!(ws.plugin_manager_view().rows().len() == count);

    let view = Arc::make_mut(&mut ws.plugins.view);
    view.analyzer_errors
        .insert(key.clone(), "Server not found".into());
    view.settings_errors
        .insert(key.clone(), "Invalid option".into());
    view.rule_warnings
        .insert(key.clone(), "Invalid rule".into());
    view.background_tools
        .entry(key.clone())
        .or_default()
        .insert(
            "worker".into(),
            session::BackgroundToolStatus {
                phase: session::BackgroundToolPhase::Paused,
                private_bytes: None,
                revision: None,
                memory_paused: true,
                pid: None,
            },
        );
    ws.plugin_refresh(window, cx);
    let view = ws.plugin_manager_view();
    let rows = view.rows();
    ensure!(rows.len() == count + 6);
    ensure!(rows[2].label.contains("Invalid rule"));
    ensure!(rows[3].label.contains("Server not found"));
    ensure!(
        matches!(&rows[3].target, Target::RetryModule(session::Action::Retry(ns)) if ns == &key.namespace)
    );
    ensure!(
        matches!(&rows[4].target, Target::RetryModule(session::Action::RetrySettings(k)) if k == key)
    );
    ensure!(
        matches!(&rows[5].target, Target::RetryModule(session::Action::RetryBackgroundTool(k, name)) if k == key && name == "worker")
    );
    press(ws, "enter", window, cx)?;
    ensure!(ws.plugin_manager_view().rows().len() == count);
    Arc::make_mut(&mut ws.plugins.view).analyzer_errors.insert(
        key.clone(),
        "Server exited while loading the project configuration. Check settings.json".into(),
    );
    ws.plugin_refresh(window, cx);
    let view = ws.plugin_manager_view();
    let rows = view.rows();
    ensure!(rows.len() > count + 6);
    let end = (4..rows.len())
        .find(|&i| rows[i].label.ends_with("settings.json"))
        .context("unclipped server reason")?;
    for i in 3..=end {
        ensure!(
            matches!(&rows[i].target, Target::RetryModule(session::Action::Retry(ns)) if ns == &key.namespace)
        );
        ensure!(ws.spacing.columns(&rows[i].label) <= layout.detail.w - 5);
    }
    let actions = ws.plugin_manager_view().into_action_rows();
    ensure!(
        matches!(&actions[end+1].target, Target::RetryModule(session::Action::RetrySettings(k)) if k == key)
    );
    Ok(())
}

#[test]
#[ignore = "requires Windows DirectWrite/DirectX"]
fn plugin_info_faults_and_commands() -> Result<()> {
    run_workspace(async |handle, app| {
        let _restore = RestoreLocale(i18n::locale());
        i18n::set_locale(Locale::SimplifiedChinese);
        let key = app.update(|app| handle.update(app, setup))??;
        capture(handle, app, "info.png")?;
        app.update(|app| {
            handle.update(app, |ws, window, cx| verify_faults(ws, window, cx, &key))
        })??;
        capture(handle, app, "faults.png")?;
        app.update(|app| {
            handle.update(app, |ws, window, cx| -> Result<()> {
                let view = Arc::make_mut(&mut ws.plugins.view);
                view.rule_warnings.clear();
                view.settings_errors.clear();
                view.background_tools.clear();
                view.analyzer_errors.clear();
                ws.plugin_refresh(window, cx);
                ensure!(
                    !ws.plugin_manager_view().rows()[1]
                        .label
                        .contains("workspace")
                );
                ws.plugins.manager.search = "alpha".into();
                press(ws, "j", window, cx)?;
                let before = ws.plugins.manager.project_snapshot();
                let view = ws.plugin_manager_view();
                let area = ws.plugin_manager_area();
                let layout = view.plugin_list_layout(area);
                let y = layout.list.y + layout.list.h - 2;
                let button = (layout.list.x..layout.list.x + layout.list.w)
                    .find(|&x| {
                        matches!(
                            view.browser_hit(area, x, y, y as f32),
                            Some(BrowserHit::Action(BrowserAction::Commands))
                        )
                    })
                    .context("commands button")?;
                click_manager(ws, (button, y), 1, window, cx)?;
                ensure!(ws.plugins.manager.showing_commands());
                let view = ws.plugin_manager_view();
                let rows = view.rows();
                ensure!(
                    rows.len() == 2
                        && rows[0].description == "alpha"
                        && rows[1].description == "beta"
                        && rows[0].label == "Inspect project"
                );
                let entries = view.entries_area(area);
                click_manager(ws, (entries.x + 1, entries.y + 1), 1, window, cx)?;
                ensure!(ws.plugins.manager.selection == 1);
                press(ws, "k", window, cx)?;
                press(ws, "j", window, cx)?;
                ensure!(ws.plugins.manager.project_snapshot() == before);
                press(ws, "escape", window, cx)?;
                ensure!(ws.plugins.manager.project_snapshot() == before);
                press(ws, "c", window, cx)?;
                ensure!(
                    ws.plugins
                        .manager
                        .selected_command(&ws.plugins.view, ws.plugins.active)
                        == Some((key.clone(), "inspect".into()))
                );
                Ok(())
            })
        })??;
        capture(handle, app, "commands.png")?;
        app.update(|app| {
            handle.update(app, |ws, window, cx| -> Result<()> {
                Arc::make_mut(&mut ws.plugins.view).modules.remove(&key);
                ensure!(
                    ws.plugins
                        .manager
                        .selected_command(&ws.plugins.view, ws.plugins.active)
                        .is_none()
                );
                press(ws, "escape", window, cx)?;
                press(ws, "c", window, cx)?;
                ensure!(ws.plugin_manager_view().rows().len() == 1);
                press(ws, "enter", window, cx)?;
                ensure!(!ws.plugins.manager.showing_commands());
                Ok(())
            })
        })??;
        Ok(())
    })
}
