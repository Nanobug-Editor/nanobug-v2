//! Native settings pages apply activation rules through the installed session.

use super::*;
use nanobug::plugins::session::{Config, RulePatch, SettingsCatalog, SettingsWrite};

/// Wait for a bounded asynchronous settings response from the supervisor.
fn answer<T>(receiver: async_channel::Receiver<T>) -> T {
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        if let Ok(value) = receiver.try_recv() {
            return value;
        }
        assert!(Instant::now() < deadline, "settings response timed out");
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// Read committed catalog data for the active fixture project.
fn catalog(editor: &Session, project: u64) -> SettingsCatalog {
    let (reply, result) = async_channel::bounded(1);
    editor
        .send(Action::SettingsCatalog {
            project: Some(project),
            reply,
        })
        .unwrap();
    answer(result).unwrap()
}

/// Send one settings page and return its acknowledgement or conflict.
fn write(editor: &Session, request: SettingsWrite) -> Result<SettingsWrite, String> {
    let (reply, result) = async_channel::bounded(1);
    editor.send(Action::WriteSettings(request, reply)).unwrap();
    answer(result)
}

#[test]
fn settings_rule_pages_validate_reload_restore_and_reopen() {
    let temp = tempfile::tempdir().unwrap();
    let profile = temp.path().join("profile");
    let archive = temp.path().join("rules.zip");
    bundle_guest(
        &archive,
        r#"name = "Rule fixture"
id = "rule-fixture"
version = "1.0.0"
[engines]
nanobug = "^0.1.0"
[[modules]]
id = "workspace"
wasm = "main.wasm"
rule = "detect.js"
[[modules]]
id = "background"
wasm = "main.wasm"
"#,
        "return false;",
        "{}",
        false,
    );
    let editor = session(&profile, false);
    let namespace = install(&editor, archive, "1.0.0");
    let mut project = project(temp.path(), 1);
    editor.projects(Some(1), vec![project.clone()]);
    let owner = key(&namespace, 1);
    wait(&editor, |view| {
        view.modules.get(&owner) == Some(&State::Unmatched)
    });
    let initial = catalog(&editor, 1);
    let record = &initial.installed[0];
    let identity = record.release.manifest.identity();
    let digest = record.release.digest.clone();
    assert_eq!(
        initial.rule_sources[&namespace]["workspace"].as_deref(),
        Ok("return false;")
    );
    assert_eq!(
        initial.rule_sources[&namespace]["background"].as_deref(),
        Ok("return true;")
    );
    let patch = |scope, before, after| SettingsWrite::Rules {
        namespace: namespace.clone(),
        digest: digest.clone(),
        scope,
        owner_was_absent: true,
        fields: vec![RulePatch {
            module: "workspace".into(),
            before,
            after,
        }],
    };
    write(
        &editor,
        patch(ConfigScope::AllProjects, None, Some(Rule::Always)),
    )
    .unwrap();
    wait(&editor, |view| {
        view.modules.get(&owner) == Some(&State::Ready)
    });
    let shared = ConfigScope::Project(1);
    let custom = Rule::Script("return false;".into());
    write(&editor, patch(shared, None, Some(custom.clone()))).unwrap();
    wait(&editor, |view| {
        view.modules.get(&owner) == Some(&State::Unmatched)
    });

    let mut draft = catalog(&editor, 1).scopes[&shared].clone();
    draft
        .plugin_mut(identity.clone())
        .settings
        .insert("unrelated".into(), serde_json::json!(7));
    editor.send(Action::StageConfig(shared, draft)).unwrap();
    wait(&editor, |view| view.configurations[&shared].draft.is_some());
    let enabled = Rule::Script("return true;".into());
    write(
        &editor,
        patch(shared, Some(custom.clone()), Some(enabled.clone())),
    )
    .unwrap();
    wait(&editor, |view| {
        view.modules.get(&owner) == Some(&State::Ready)
    });
    let view = editor.view();
    let state = &view.configurations[&shared];
    assert_eq!(
        state
            .draft
            .as_ref()
            .unwrap()
            .plugin(&namespace)
            .unwrap()
            .settings["unrelated"],
        7
    );
    assert!(
        state
            .applied
            .plugin(&namespace)
            .unwrap()
            .settings
            .is_empty()
    );
    let before_rejection = state.applied.clone();
    drop(view);
    let disk_before = fs::read(project.root.join(".nb/plugins.json")).unwrap();
    let invalid = Rule::Script("return (;".into());
    let mut invalid_page = patch(shared, Some(enabled.clone()), Some(invalid));
    if let SettingsWrite::Rules { fields, .. } = &mut invalid_page {
        fields.insert(
            0,
            RulePatch {
                module: "background".into(),
                before: None,
                after: Some(Rule::Never),
            },
        );
    }
    assert!(write(&editor, invalid_page).is_err());
    assert_eq!(catalog(&editor, 1).scopes[&shared], before_rejection);
    assert_eq!(
        fs::read(project.root.join(".nb/plugins.json")).unwrap(),
        disk_before
    );
    assert!(
        write(&editor, patch(shared, Some(custom), None))
            .err()
            .unwrap()
            .contains("changed in another view")
    );
    assert!(
        write(
            &editor,
            patch(ConfigScope::ProjectLocal(1), None, Some(Rule::Never))
        )
        .is_err()
    );

    drop(editor);
    project.id = 7;
    let reopened = session(&profile, false);
    reopened.projects(Some(7), vec![project.clone()]);
    let owner = key(&namespace, 7);
    wait(&reopened, |view| {
        view.modules.get(&owner) == Some(&State::Ready)
    });
    let scope = ConfigScope::Project(7);
    assert_eq!(
        catalog(&reopened, 7).scopes[&scope]
            .plugin(&namespace)
            .unwrap()
            .rules["workspace"],
        enabled
    );
    write(&reopened, patch(scope, Some(enabled), None)).unwrap();
    assert!(
        catalog(&reopened, 7).scopes[&scope]
            .plugin(&namespace)
            .is_none()
    );
    write(
        &reopened,
        patch(ConfigScope::AllProjects, Some(Rule::Always), None),
    )
    .unwrap();
    wait(&reopened, |view| {
        view.modules.get(&owner) == Some(&State::Unmatched)
    });
    let saved: Config =
        serde_json::from_slice(&fs::read(project.root.join(".nb/plugins.json")).unwrap()).unwrap();
    assert!(saved.plugin(&namespace).is_none());
}
