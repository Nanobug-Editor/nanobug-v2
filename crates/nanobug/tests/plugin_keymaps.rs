//! Package mappings are validated before install and survive a cold registry reload.

use nanobug::plugins::package::{HostCompatibility, InstallStore, parse_leader_keys};
use std::{
    fs::{self, File},
    io::Write,
    path::Path,
};
use zip::{ZipWriter, write::SimpleFileOptions};

const KEYMAPS: &str = r#"
version = 1
[[groups]]
keys = "<leader>g"
title = "Git"
translations = { zh-CN = "版本控制" }
[[bindings]]
keys = "<leader>gg"
command = "open"
translations = { zh-CN = "打开 Git 面板" }
"#;

fn manifest(path: Option<&str>) -> String {
    let file = path.map_or(String::new(), |path| format!("keymaps={path:?}\n"));
    format!(
        "name='Fixture'\nid='fixture'\nversion='1.0.0'\n{file}\n\
         [engines]\nnanobug='*'\n[[modules]]\nid='git'\n\
         [[commands]]\nid='open'\ntitle='Open panel'\nmodule='git'\nkey='F12'\n\
         [[commands]]\nid='other'\ntitle='Other action'\nmodule='git'\n"
    )
}

fn archive(path: &Path, manifest: &str, keymaps: Option<&str>) {
    let mut zip = ZipWriter::new(File::create(path).unwrap());
    zip.start_file("nanobug-plugin.toml", SimpleFileOptions::default())
        .unwrap();
    zip.write_all(manifest.as_bytes()).unwrap();
    if let Some(keymaps) = keymaps {
        zip.start_file("keymaps.toml", SimpleFileOptions::default())
            .unwrap();
        zip.write_all(keymaps.as_bytes()).unwrap();
    }
    zip.finish().unwrap();
}

#[test]
fn install_validates_separate_profiles_without_allowing_foreign_default_keys() {
    let temp = tempfile::tempdir().unwrap();
    let store = InstallStore::new(temp.path().join("plugins"));
    let archive_path = temp.path().join("profile.zip");
    let manifest = manifest(Some("keymaps.toml"));
    let profile = r#"
[[profiles]]
name = "alternate"
[[profiles.bindings]]
keys = "F11"
command = "buffer.pin"
when = 'focus == "editor"'
[[profiles.bindings]]
keys = "F12"
command = "other"
"#;
    let valid = format!("{KEYMAPS}{profile}");
    archive(&archive_path, &manifest, Some(&valid));
    let prepared = store.prepare(&archive_path).unwrap();
    let installed = store.install(prepared, &Default::default()).unwrap();
    assert_eq!(
        installed
            .release
            .command_key(&installed.release.manifest.commands[0]),
        Some("<leader>gg")
    );
    for malformed in [
        valid.replace("command = \"open\"", "command = \"buffer.pin\""),
        valid.replace("keys = \"F12\"", "keys = \"invalid key typo\""),
        valid.replace("command = \"other\"", "command = \"missing\""),
        valid.replace("name = \"alternate\"", "name = \"plugin.other.profile\""),
        valid.replace("focus ==", "focus &&&"),
        valid.replace("[[profiles]]", "[[profiles]]\nactive=true"),
        format!("{valid}{profile}"),
    ] {
        archive(&archive_path, &manifest, Some(&malformed));
        assert!(store.prepare(&archive_path).is_err(), "{malformed}");
    }
}

#[test]
fn only_a_negotiated_package_enables_the_private_worker_command_channel() {
    let folder = tempfile::tempdir().unwrap();
    let zip = folder.path().join("plugin.zip");
    let store = InstallStore::new(folder.path().join("profile"));
    archive(&zip, &manifest(None), None);
    let old = store.prepare(&zip).unwrap().release;
    assert!(old.worker_compatibility().is_none());
    archive(
        &zip,
        &format!(
            "experiments.commands='commands-1'\n{}",
            manifest(None).replace("key='F12'", "api={access='user'}")
        ),
        None,
    );
    let new = store.prepare(&zip).unwrap().release;
    let policy = serde_json::to_value(new.worker_compatibility()).unwrap();
    assert_eq!(policy["commands"], true);
}

#[test]
fn sdk_command_examples_install_as_user_actions_in_the_documented_contexts() {
    use nanobug::plugins::package::CommandContext::{EditorNormal, EditorVisual, Explorer};
    use nanobug_plugin_sdk::commands::Access;

    let folder = tempfile::tempdir().unwrap();
    let zip = folder.path().join("plugin.zip");
    let guide = include_str!(concat!(
        env!("NANOBUG_WORKSPACE_DIR"),
        "/plugins/sdk/README.md"
    ));
    let mut actions = Vec::new();
    for snippet in guide.split("```toml").skip(1) {
        let (example, _) = snippet.split_once("```").unwrap();
        if !example.contains("[[commands]]") {
            continue;
        }
        let manifest = format!(
            "name='Example'\nid='example'\nversion='1.0.0'\n{example}\n\
             [engines]\nnanobug='*'\n[[modules]]\nid='main'\n"
        );
        archive(&zip, &manifest, None);
        let store = InstallStore::new(folder.path().join(format!("profile-{}", actions.len())));
        let installed = store
            .install(store.prepare(&zip).unwrap(), &Default::default())
            .unwrap();
        let release = installed.release;
        for command in &release.manifest.commands {
            assert_eq!(release.manifest.command_access(command), Access::User);
            actions.push(command.clone());
        }
    }
    let menu = actions.iter().find(|c| c.context_menu).unwrap();
    assert!(menu.applies(Explorer));
    assert!(!menu.applies(EditorNormal) && !menu.applies(EditorVisual));
    let editor = actions
        .iter()
        .find(|c| c.key.as_deref() == Some("F12"))
        .unwrap();
    assert!(editor.applies(EditorNormal) && editor.applies(EditorVisual));
    assert!(!editor.applies(Explorer));
}

#[test]
fn command_declarations_require_a_contract_and_unique_local_aliases() {
    let folder = tempfile::tempdir().unwrap();
    let zip = folder.path().join("plugin.zip");
    let store = InstallStore::new(folder.path().join("profile"));
    let declared = manifest(None).replace(
        "key='F12'",
        "key='F12'\napi={ access='user', aliases=['show'], parameters=[{name='lines',kind='integer',default=3}] }",
    );
    archive(&zip, &declared, None);
    assert!(store.prepare(&zip).is_err());
    let valid = format!("experiments.commands='commands-1'\n{declared}");
    archive(&zip, &valid, None);
    let installed = store
        .install(store.prepare(&zip).unwrap(), &Default::default())
        .unwrap();
    assert_eq!(installed.release.manifest.commands[0].id, "open");
    let records = store.list().unwrap();
    assert_eq!(
        serde_json::to_value(&records[0].release.manifest.commands[0]).unwrap()["api"]["aliases"]
            [0],
        "show"
    );
    for invalid in [
        valid.replace("'show'", "'other'"),
        valid.replace("'show'", "'open'"),
        valid.replace("'show'", "'workspace.any'"),
        valid.replace("default=3", "default='3'"),
        valid.replace("access='user'", "access='internal'"),
        valid.replace("name='lines'", "name='context'"),
        valid.replace("access='user'", "origin='user'"),
    ] {
        archive(&zip, &invalid, None);
        assert!(store.prepare(&zip).is_err(), "{invalid}");
    }
}

#[test]
fn package_keymaps_are_cached_localized_and_used_for_default_precedence() {
    let folder = tempfile::tempdir().unwrap();
    let zip = folder.path().join("plugin.zip");
    let profile = folder.path().join("profile");
    let store = InstallStore::new(profile.clone());
    archive(&zip, &manifest(Some("keymaps.toml")), Some(KEYMAPS));
    let prepared = store.prepare(&zip).unwrap();
    let release = &prepared.release;
    assert_eq!(
        release.command_key(&release.manifest.commands[0]),
        Some("<leader>gg")
    );
    assert_eq!(release.keymaps.groups[0].title("zh-CN"), "版本控制");
    let binding = release.command_mapping("open").unwrap();
    assert_eq!(binding.title("zh-CN", "Open panel"), "打开 Git 面板");
    assert_eq!(binding.title("en", "Open panel"), "Open panel");
    let installed = store.install(prepared, &Default::default()).unwrap();
    assert!(installed.shortcut_order["open"] > 0);
    // The next session uses installed metadata, not the original source or a per-key disk read.
    fs::write(&zip, "source no longer contains the archive").unwrap();
    let records = InstallStore::new(profile).list().unwrap();
    assert_eq!(records[0].release.keymaps.bindings[0].keys, "<leader>gg");
    assert_eq!(records[0].shortcut_order, installed.shortcut_order);
}

#[test]
fn upgrade_keeps_a_legacy_leader_slot_but_rechecks_a_changed_suffix() {
    let folder = tempfile::tempdir().unwrap();
    let zip = folder.path().join("plugin.zip");
    let profile = folder.path().join("profile");
    let store = InstallStore::new(profile.clone());
    let install = |manifest: &str, maps: Option<&str>| {
        archive(&zip, manifest, maps);
        store
            .install(store.prepare(&zip).unwrap(), &Default::default())
            .unwrap()
    };
    let original = install(&manifest(None).replace("F12", "leader g g"), None);
    let new = manifest(Some("keymaps.toml")).replace("1.0.0", "1.1.0");
    let upgrade = install(&new, Some(KEYMAPS));
    assert_eq!(upgrade.shortcut_order, original.shortcut_order);
    let restored = InstallStore::new(profile).list().unwrap();
    assert_eq!(restored[0].shortcut_order, original.shortcut_order);
    let changed = install(
        &new.replace("1.1.0", "1.2.0"),
        Some(&KEYMAPS.replace("<leader>gg", "<leader>gG")),
    );
    assert!(changed.shortcut_order["open"] > original.shortcut_order["open"]);
}

#[test]
fn package_keymaps_use_the_same_validation_for_development_directories() {
    let folder = tempfile::tempdir().unwrap();
    let source = folder.path().join("build");
    fs::create_dir(&source).unwrap();
    fs::write(
        source.join("nanobug-plugin.toml"),
        manifest(Some("keymaps.toml")),
    )
    .unwrap();
    fs::write(source.join("keymaps.toml"), KEYMAPS).unwrap();
    let store = InstallStore::with_compatibility(
        folder.path().join("profile"),
        HostCompatibility::current(true),
    );
    let prepared = store.prepare_directory(&source).unwrap();
    assert_eq!(prepared.release.keymaps.bindings[0].command, "open");
    fs::write(
        source.join("keymaps.toml"),
        KEYMAPS.replace("command = \"open\"", "command = \"missing\""),
    )
    .unwrap();
    assert!(store.prepare_directory(&source).is_err());
}

#[test]
fn package_keymaps_reject_invalid_files_and_cross_references() {
    let folder = tempfile::tempdir().unwrap();
    let zip = folder.path().join("plugin.zip");
    let store = InstallStore::new(folder.path().join("profile"));
    for invalid in [
        KEYMAPS.replace("version = 1", "version = 2"),
        KEYMAPS.replace("version = 1", "version = 1\nunknown = true"),
        KEYMAPS.replace("command = \"open\"", "command = \"missing\""),
        KEYMAPS.replace("<leader>gg", "<leader>g g"),
        KEYMAPS.replace("<leader>gg", "<leader>é"),
        KEYMAPS.replace("<leader>gg", "<leader>123456789"),
        KEYMAPS.replace("keys = \"<leader>g\"", "keys = \"<leader>x\""),
        format!("{KEYMAPS}\n[[bindings]]\nkeys='<leader>gx'\ncommand='open'\n"),
        format!("{KEYMAPS}\n[[bindings]]\nkeys='<leader>ggx'\ncommand='other'\n"),
        " ".repeat(128 * 1024 + 1),
    ] {
        archive(&zip, &manifest(Some("keymaps.toml")), Some(&invalid));
        assert!(store.prepare(&zip).is_err());
    }
    archive(&zip, &manifest(Some("keymaps.toml")), None);
    assert!(store.prepare(&zip).is_err());
    archive(&zip, &manifest(Some("../keymaps.toml")), Some(KEYMAPS));
    assert!(store.prepare(&zip).is_err());
    assert_eq!(parse_leader_keys("<leader>gG"), Some("gG".into()));
    assert_eq!(parse_leader_keys("<leader>g?"), Some("g?".into()));
}

#[test]
fn package_keymaps_revalidate_cached_commands_and_accept_legacy_indexes() {
    let folder = tempfile::tempdir().unwrap();
    let zip = folder.path().join("plugin.zip");
    let profile = folder.path().join("profile");
    let store = InstallStore::new(profile.clone());
    archive(&zip, &manifest(Some("keymaps.toml")), Some(KEYMAPS));
    store
        .install(store.prepare(&zip).unwrap(), &Default::default())
        .unwrap();
    let index = profile.join("installed.json");
    let mut records: serde_json::Value =
        serde_json::from_slice(&fs::read(&index).unwrap()).unwrap();
    let release = &mut records
        .as_object_mut()
        .unwrap()
        .values_mut()
        .next()
        .unwrap()["release"];
    release["keymaps"]["bindings"][0]["command"] = "missing".into();
    fs::write(&index, serde_json::to_vec(&records).unwrap()).unwrap();
    assert!(store.list().is_err());

    // Before this feature, neither cached keymaps nor a manifest keymap path existed.
    let release = &mut records
        .as_object_mut()
        .unwrap()
        .values_mut()
        .next()
        .unwrap()["release"];
    release.as_object_mut().unwrap().remove("keymaps");
    release["manifest"]
        .as_object_mut()
        .unwrap()
        .remove("keymaps");
    fs::write(&index, serde_json::to_vec(&records).unwrap()).unwrap();
    let restored = store.list().unwrap();
    assert!(restored[0].release.keymaps.bindings.is_empty());
    assert_eq!(
        restored[0]
            .release
            .command_key(&restored[0].release.manifest.commands[0]),
        Some("F12")
    );
}
