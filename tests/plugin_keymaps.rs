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
