//! 通过正式 Session 设置入口验证本机程序路径，不替换 Git 输出。

use super::*;
use nanobug::plugins::session::{SettingPatch, SettingsCatalog, SettingsWrite};
use std::collections::BTreeMap;

/// 等待设置服务答复，避免无期限挂起集成测试。
fn answer<T>(result: async_channel::Receiver<T>) -> T {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        if let Ok(value) = result.try_recv() {
            return value;
        }
        assert!(Instant::now() < deadline, "executable settings timed out");
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// 读取对话框使用的已提交配置目录。
fn catalog(editor: &Session) -> SettingsCatalog {
    let (reply, result) = async_channel::bounded(1);
    editor
        .send(Action::SettingsCatalog {
            project: None,
            reply,
        })
        .unwrap();
    answer(result).unwrap()
}

/// 有效路径跨重启保留；失效候选不能覆盖它，也不能将版本检查失败当成功。
#[test]
fn executable_setting_apply_preserves_valid_git_after_rejected_candidate() {
    let temp = tempfile::tempdir().unwrap();
    let archive = temp.path().join("git-settings.zip");
    let profile = temp.path().join("profile");
    bundle_guest(
        &archive,
        r#"name = "Git settings fixture"
id = "git-settings"
version = "1.0.0"
permissions = ["run_tool"]
[engines]
nanobug = "^0.1.0"
[settings.git-path]
title = "Git"
default = ""
executable = { name = "git", version_args = ["--version"], version_prefix = "git version " }
[tools.git]
path_setting = "git-path"
[[modules]]
id = "workspace"
wasm = "main.wasm"
rule = "detect.js"
"#,
        "return false;",
        "{}",
        false,
    );
    let editor = session(&profile, false);
    let namespace = install(&editor, archive, "1.0.0");
    let initial = catalog(&editor);
    let digest = initial.installed[0].release.digest.clone();
    let output = std::process::Command::new(if cfg!(windows) { "where.exe" } else { "which" })
        .arg("git")
        .output()
        .expect("installed Git locator");
    assert!(
        output.status.success(),
        "Git must be installed for this acceptance test"
    );
    let path = String::from_utf8(output.stdout)
        .unwrap()
        .lines()
        .next()
        .unwrap()
        .trim()
        .to_owned();
    let patch =
        |before: BTreeMap<String, serde_json::Value>, value: &str| SettingsWrite::Manifest {
            namespace: namespace.clone(),
            digest: digest.clone(),
            scope: ConfigScope::AllProjects,
            owner_was_absent: before.is_empty(),
            fields: vec![SettingPatch {
                id: "git-path".into(),
                before,
                after: BTreeMap::from([("git-path".into(), serde_json::json!(value))]),
                restore_snapshot: false,
            }],
        };
    let write = |request| {
        let (reply, result) = async_channel::bounded(1);
        editor.send(Action::WriteSettings(request, reply)).unwrap();
        answer(result)
    };
    assert!(write(patch(BTreeMap::new(), &path)).is_ok());
    let saved = catalog(&editor).scopes[&ConfigScope::AllProjects].clone();
    let invalid = temp.path().join("invalid git.exe");
    fs::write(&invalid, "not an executable").unwrap();
    let before = BTreeMap::from([("git-path".into(), serde_json::json!(path))]);
    assert!(write(patch(before, invalid.to_str().unwrap())).is_err());
    assert_eq!(catalog(&editor).scopes[&ConfigScope::AllProjects], saved);
    drop(editor);
    let reopened = session(&profile, false);
    assert_eq!(catalog(&reopened).scopes[&ConfigScope::AllProjects], saved);
}
