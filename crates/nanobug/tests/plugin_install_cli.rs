//! Real command-line processes install ZIPs without opening the native editor or touching its profile.

use nanobug::plugins::package::InstallStore;
use serde_json::Value;
use std::{
    ffi::OsStr,
    fs::{self, File},
    io::Write,
    path::Path,
    process::{Command, Output, Stdio},
    time::{Duration, Instant},
};
use zip::{ZipWriter, write::SimpleFileOptions};

#[test]
fn pack_plugin_collects_root_markdown_without_overwriting_existing_archives() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::write(
        root.join("nanobug-plugin.toml"),
        "name='Fixture'\nid='demo'\nversion='1.0.0'\n[engines]\nnanobug='^0.1.1'\n",
    )
    .unwrap();
    for (name, text) in [
        ("README", "# English"),
        ("README_jp", "日本語"),
        ("README_zh", "中文"),
        ("README.md", "development"),
    ] {
        fs::write(root.join(name), text).unwrap();
    }
    let args = [
        OsStr::new("--pack-plugin"),
        OsStr::new("."),
        OsStr::new("三语.zip"),
    ];
    assert!(run(root, &args).status.success());
    let archive = root.join("三语.zip");
    let original = fs::read(&archive).unwrap();
    let store = InstallStore::new(root.join("profile"));
    let package = store.prepare(&archive).unwrap();
    assert_eq!(package.release.readmes.documents().len(), 3);
    assert!(!package.release.files.contains_key("README.md"));
    assert!(!run(root, &args).status.success());
    assert_eq!(fs::read(archive).unwrap(), original);
}

/// Write a minimal real package with the supplied identity and version.
fn package(path: &Path, name: &str, id: &str, version: &str) {
    let mut zip = ZipWriter::new(File::create(path).unwrap());
    zip.start_file("nanobug-plugin.toml", SimpleFileOptions::default())
        .unwrap();
    write!(
        zip,
        "name={name:?}\nid={id:?}\nversion={version:?}\n[engines]\nnanobug='^0.1.1'\n"
    )
    .unwrap();
    zip.finish().unwrap();
}

/// Invoke the shipped binary interface, bounding accidental GUI startup or stalled requests.
fn run(root: &Path, args: &[&OsStr]) -> Output {
    run_localized(root, args, "en")
}

/// Select a child process locale without changing the test runner's environment.
fn run_localized(root: &Path, args: &[&OsStr], language: &str) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_nanobug"))
        .current_dir(root)
        .args(args)
        .env("NANOBUG_LANG", language)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let until = Instant::now() + Duration::from_secs(30);
    while child.try_wait().unwrap().is_none() {
        if Instant::now() >= until {
            child.kill().unwrap();
            let output = child.wait_with_output().unwrap();
            panic!("Installer did not exit without a GUI: {output:?}");
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    child.wait_with_output().unwrap()
}

#[test]
fn cli_localizes_diagnostics_but_keeps_json_protocol_and_identity_stable() {
    let temp = tempfile::tempdir().unwrap();
    for (language, diagnostic) in [
        ("en", "--install-plugin expects one or more ZIP paths"),
        ("zh-CN", "--install-plugin 需要一个或多个 ZIP 路径"),
    ] {
        let root = temp.path().join(language);
        fs::create_dir(&root).unwrap();
        let output = run_localized(&root, &[OsStr::new("--install-plugin")], language);
        assert_eq!(output.status.code(), Some(2));
        assert!(
            String::from_utf8(output.stderr)
                .unwrap()
                .contains(diagnostic)
        );
        package(&root.join("插件.zip"), "Canonical", "fixture", "1.0.0");
        let output = run_localized(
            &root,
            &[
                OsStr::new("--install-plugin"),
                OsStr::new("插件.zip"),
                OsStr::new("--plugin-profile"),
                OsStr::new("profile"),
            ],
            language,
        );
        assert!(output.status.success(), "{output:?}");
        let report: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(report["installed"], 1);
        assert_eq!(report["results"][0]["status"], "installed");
        assert_eq!(report["results"][0]["name"], "Canonical");
        assert_eq!(report["results"][0]["id"], "fixture");
    }
}

/// A single process accepts several ZIPs and emits the same structured receipt to stdout and disk.
#[test]
fn cli_installs_multiple_unicode_paths_without_opening_a_window() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    package(&root.join("插件 one.zip"), "One", "one", "1.0.0");
    package(&root.join("second.zip"), "Two", "two", "2.0.0");
    let output = run(
        root,
        &[
            OsStr::new("--install-plugin"),
            OsStr::new("插件 one.zip"),
            OsStr::new("second.zip"),
            OsStr::new("--plugin-profile"),
            OsStr::new("测试 profile"),
            OsStr::new("--install-report"),
            OsStr::new("result.json"),
        ],
    );
    assert!(output.status.success(), "{output:?}");
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["installed"], 2);
    assert_eq!(report["failed"], 0);
    assert_eq!(report["results"][0]["id"], "one");
    assert_eq!(report["results"][1]["id"], "two");
    assert_eq!(report["results"][0]["status"], "installed");
    let saved: Value =
        serde_json::from_slice(&fs::read(root.join("result.json")).unwrap()).unwrap();
    assert_eq!(saved, report);
    let installed = InstallStore::new(root.join("测试 profile")).list().unwrap();
    assert_eq!(installed.len(), 2);
    assert!(!root.join("测试 profile/local-zip-directory.json").exists());
}

/// Rejected archives report failure without preventing a later upgrade or corrupting its history.
#[test]
fn cli_reports_partial_failure_and_preserves_upgrade_history() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let archive = root.join("fixture.zip");
    package(&archive, "Fixture", "fixture", "1.0.0");
    let base_args = [
        OsStr::new("--plugin-profile"),
        OsStr::new("profile"),
        OsStr::new("--install-plugin"),
        OsStr::new("fixture.zip"),
    ];
    assert!(run(root, &base_args).status.success());
    package(&archive, "Fixture", "fixture", "1.1.0");
    fs::write(root.join("bad.zip"), "not a ZIP").unwrap();
    let output = run(
        root,
        &[
            OsStr::new("--plugin-profile"),
            OsStr::new("profile"),
            OsStr::new("--install-plugin"),
            OsStr::new("bad.zip"),
            OsStr::new("--install-plugin"),
            OsStr::new("fixture.zip"),
        ],
    );
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["installed"], 1);
    assert_eq!(report["failed"], 1);
    assert_eq!(report["results"][0]["status"], "failed");
    assert!(!report["results"][0]["error"].as_str().unwrap().is_empty());
    let current = InstallStore::new(root.join("profile"))
        .list()
        .unwrap()
        .remove(0);
    assert_eq!(current.release.manifest.version.to_string(), "1.1.0");
    assert_eq!(
        current
            .previous
            .unwrap()
            .release
            .manifest
            .version
            .to_string(),
        "1.0.0"
    );
}

/// Invalid arguments and unsafe report destinations fail before installing or overwriting data.
#[test]
fn cli_rejects_bad_arguments_and_report_collisions_before_installing() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    package(&root.join("fixture.zip"), "Fixture", "fixture", "1.0.0");
    let bytes = fs::read(root.join("fixture.zip")).unwrap();
    for args in [
        vec!["--install-plugin", "--plugin-profile", "profile"],
        vec![
            "--install-plugin",
            "fixture.zip",
            "--unexpected",
            "--plugin-profile",
            "profile",
        ],
        vec![
            "--install-plugin",
            "fixture.zip",
            "--plugin-profile",
            "profile",
            "--install-report",
            "fixture.zip",
        ],
        vec![
            "--install-plugin",
            "fixture.zip",
            "--plugin-profile",
            "profile",
            "--install-report",
            "profile/installed.json",
        ],
    ] {
        let args = args.iter().map(OsStr::new).collect::<Vec<_>>();
        let output = run(root, &args);
        assert_eq!(output.status.code(), Some(2), "{output:?}");
        assert!(!output.stderr.is_empty());
        assert!(
            InstallStore::new(root.join("profile"))
                .list()
                .unwrap()
                .is_empty()
        );
        assert_eq!(fs::read(root.join("fixture.zip")).unwrap(), bytes);
    }
    let output = run(
        root,
        &[
            OsStr::new("--install-plugin"),
            OsStr::new("missing.zip"),
            OsStr::new("--plugin-profile"),
            OsStr::new("profile"),
            OsStr::new("--install-report"),
            OsStr::new("./missing.zip"),
        ],
    );
    assert_eq!(output.status.code(), Some(2), "{output:?}");
    assert!(!root.join("missing.zip").exists());
}

/// End-of-options protects literal ZIP filenames that would otherwise be parsed as switches.
#[test]
fn cli_accepts_literal_zip_names_after_end_of_options() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    package(
        &root.join("--plugin-profile"),
        "Literal",
        "literal",
        "1.0.0",
    );
    let output = run(
        root,
        &[
            OsStr::new("--plugin-profile"),
            OsStr::new("profile"),
            OsStr::new("--install-plugin"),
            OsStr::new("--"),
            OsStr::new("--plugin-profile"),
        ],
    );
    assert!(output.status.success(), "{output:?}");
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["results"][0]["id"], "literal");
    assert_eq!(report["installed"], 1);
}
