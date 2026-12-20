//! Prepare a private normal profile and real repositories for release-window Git acceptance.
//! Run `cargo run --example git_plugin_setup -- [Git ZIP]` with this checkout's
//! `nanobug-plugin-runtime` copied beside the example executable in `target/debug/examples/`.
//! Existing marked fixtures are preserved, including changes made during manual acceptance.

use anyhow::{Context, Result, ensure};
use nanobug::plugins::session::{
    Action, ConfigScope, Key, Options, Project, Session, SettingPatch, SettingsWrite, State, View,
};
use nanobug_plugin_sdk::{Instance, Permission};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    process::Command,
    sync::Arc,
    time::{Duration, Instant},
};

/// Poll published state with a bounded deadline and useful supervisor diagnostics.
fn wait(session: &Session, predicate: impl Fn(&View) -> bool) -> Result<Arc<View>> {
    let deadline = Instant::now() + Duration::from_secs(40);
    loop {
        let view = session.view();
        if predicate(&view) {
            return Ok(view);
        }
        ensure!(
            Instant::now() < deadline,
            "Setup timed out: {}; {:?}",
            view.message,
            view.modules
        );
        std::thread::sleep(Duration::from_millis(30));
    }
}

/// Await an acknowledged public Session operation without hanging this command indefinitely.
fn receive<T>(receiver: async_channel::Receiver<Result<T, String>>) -> Result<T> {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        match receiver.try_recv() {
            Ok(result) => return result.map_err(anyhow::Error::msg),
            Err(async_channel::TryRecvError::Closed) => {
                anyhow::bail!("Session acknowledgement closed")
            }
            Err(async_channel::TryRecvError::Empty) => {
                ensure!(
                    Instant::now() < deadline,
                    "Session acknowledgement timed out"
                );
                std::thread::sleep(Duration::from_millis(20));
            }
        }
    }
}

/// Finish persistence and wait for supervisor shutdown before reusing this isolated profile.
fn close(session: Session, updates: async_channel::Receiver<()>) -> Result<()> {
    let (reply, response) = async_channel::bounded(1);
    session.send(Action::FlushForExit(reply))?;
    receive(response)?;
    drop(session);
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        match updates.try_recv() {
            Err(async_channel::TryRecvError::Closed) => return Ok(()),
            Ok(()) | Err(async_channel::TryRecvError::Empty) => {
                ensure!(Instant::now() < deadline, "Session shutdown timed out");
                std::thread::sleep(Duration::from_millis(20));
            }
        }
    }
}

/// Run only the selected local Git in one fixture directory, with no inherited repository override.
fn git(executable: &Path, directory: &Path, args: &[&str]) -> Result<()> {
    let mut command = Command::new(executable);
    command
        .current_dir(directory)
        .args(args)
        .env("GIT_TERMINAL_PROMPT", "0");
    for name in [
        "GIT_DIR",
        "GIT_WORK_TREE",
        "GIT_INDEX_FILE",
        "GIT_COMMON_DIR",
    ] {
        command.env_remove(name);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x08000000);
    }
    let output = command.output().context("execute installed Git")?;
    ensure!(
        output.status.success(),
        "Git {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    Ok(())
}

/// Set fixture-local identity and line endings; user Git configuration remains untouched.
fn init(executable: &Path, directory: &Path) -> Result<()> {
    fs::create_dir_all(directory.join("src"))?;
    for args in [
        vec!["init", "-b", "main"],
        vec!["config", "user.name", "Nanobug Git 验收"],
        vec!["config", "user.email", "git-preview@example.invalid"],
        vec!["config", "core.autocrlf", "false"],
        vec!["config", "commit.gpgsign", "false"],
        vec!["config", "core.hooksPath", ".git/fixture-no-hooks"],
    ] {
        git(executable, directory, &args)?;
    }
    Ok(())
}

/// Commit fixture contents through real Git so history, parent versions and index are authentic.
fn commit(executable: &Path, directory: &Path, message: &str) -> Result<()> {
    git(executable, directory, &["add", "."])?;
    git(executable, directory, &["commit", "-m", message])
}

/// Generate a readable Rust file with separated modifications, deletions and horizontal overflow.
fn long_source(version: u8) -> String {
    let mut text = "// 中文路径：检查语法高亮、行号槽、选择多行和同步滚动。\n".to_owned();
    for line in 1..=180 {
        if version >= 1 && (70..=74).contains(&line) {
            continue;
        }
        let value = if version >= 1 && (30..=34).contains(&line) {
            1000 + line
        } else {
            line
        };
        let value = if version >= 2 && (130..=135).contains(&line) {
            2000 + line
        } else {
            value
        };
        text.push_str(&format!(
            "pub const ITEM_{line:03}: usize = {value}; // 示例第 {line} 行\n"
        ));
        if line == 100 {
            text.push_str("pub const LONG_TEXT: &str = \"水平滚动演示：这一行保留足够长的正文，观察左右差异区的内容裁剪与相向行号槽；horizontal scrolling keeps both code panes independently readable across the entire comparison width.\";\n");
        }
    }
    if version >= 1 {
        text.push_str("pub fn added_in_commit() -> &'static str { \"已提交的新增内容\" }\n");
    }
    if version >= 2 {
        text.push_str("pub fn pending_change() -> &'static str { \"工作区新增内容\" }\n");
    }
    text
}

/// Build browsing and merge scenarios once; never reset or overwrite existing acceptance work.
fn fixtures(executable: &Path, directory: &Path) -> Result<(PathBuf, PathBuf)> {
    let browse = directory.join("浏览与差异");
    let merge = directory.join("合并冲突");
    let marker = directory.join(".git-plugin-setup-v1");
    if marker.is_file() {
        ensure!(
            browse.join(".git").is_dir() && merge.join(".git").is_dir(),
            "Marked fixtures are incomplete"
        );
        return Ok((browse, merge));
    }
    ensure!(
        !directory.exists() || fs::read_dir(directory)?.next().is_none(),
        "Fixture directory is nonempty and unrecognized: {}",
        directory.display()
    );
    fs::create_dir_all(directory)?;
    init(executable, &browse)?;
    fs::write(browse.join("src/中文 模块.rs"), long_source(0))?;
    fs::write(
        browse.join("src/已暂存.rs"),
        "pub const STAGED: usize = 1;\n",
    )?;
    fs::write(
        browse.join("src/混合改动.rs"),
        "pub const FIRST: usize = 1;\npub const SECOND: usize = 2;\n",
    )?;
    fs::write(
        browse.join("README.md"),
        "# Git 插件发行版验收\n\n按 <leader>gg 打开面板。中文、三级分支、提交详情和长差异均由真实 Git 提供。\n",
    )?;
    commit(executable, &browse, "初始化：中文文件与长差异夹具")?;
    for step in 1..=14 {
        fs::write(
            browse.join("src/历史.rs"),
            format!("pub const HISTORY_STEP: usize = {step};\n"),
        )?;
        commit(
            executable,
            &browse,
            &format!("历史 {step:02}：检查提交列表的移动与滚动"),
        )?;
    }
    fs::write(browse.join("src/中文 模块.rs"), long_source(1))?;
    commit(
        executable,
        &browse,
        "新增、修改与删除的完整对比\n\n这是一段中文提交说明。\n打开后检查文件树、完整提交信息、左右差异与行号槽。",
    )?;
    for branch in [
        "feat/xiaoming/v1.0.8",
        "feat/xiaohong/v2",
        "fix/窗口/输入法",
    ] {
        git(executable, &browse, &["branch", branch])?;
    }
    git(executable, &browse, &["tag", "v1.0.0"])?;
    git(executable, directory, &["init", "--bare", "origin.git"])?;
    let remote = directory.join("origin.git");
    git(
        executable,
        &browse,
        &[
            "remote",
            "add",
            "origin",
            remote.to_str().context("remote path is not UTF-8")?,
        ],
    )?;
    git(executable, &browse, &["push", "origin", "--all"])?;
    git(executable, &browse, &["push", "origin", "--tags"])?;
    git(executable, &browse, &["checkout", "feat/xiaoming/v1.0.8"])?;
    git(
        executable,
        &browse,
        &["branch", "--set-upstream-to=origin/feat/xiaoming/v1.0.8"],
    )?;
    fs::write(
        browse.join("src/已暂存.rs"),
        "pub const STAGED: usize = 100;\n",
    )?;
    fs::write(
        browse.join("src/混合改动.rs"),
        "pub const FIRST: usize = 10;\npub const SECOND: usize = 2;\n",
    )?;
    git(
        executable,
        &browse,
        &["add", "src/已暂存.rs", "src/混合改动.rs"],
    )?;
    fs::write(
        browse.join("src/混合改动.rs"),
        "pub const FIRST: usize = 10;\npub const SECOND: usize = 20;\n",
    )?;
    fs::write(browse.join("src/中文 模块.rs"), long_source(2))?;
    fs::write(
        browse.join("src/未跟踪.rs"),
        "pub fn new_file() -> &'static str { \"可勾选提交的新文件\" }\n",
    )?;

    init(executable, &merge)?;
    let simple = "pub fn label() -> &'static str { \"旧左端 + 旧右端\" }\n";
    let manual = "// 原始页眉\npub fn render() {\n    let padding = 1;\n    let width = 80;\n    let height = 24;\n    let title = \"原始标题\";\n    println!(\"{title}: {width} x {height} / {padding}\");\n}\n// 原始页脚\n";
    fs::write(merge.join("src/简单冲突.rs"), simple)?;
    fs::write(merge.join("src/手动冲突.rs"), manual)?;
    fs::write(
        merge.join("README.md"),
        "# 三栏合并验收\n\n当前 main；选中 feat/合入，在 m 菜单选择合并。\n简单冲突支持自动合成同一行两处修改；手动冲突用于编辑结果、保存及完成合并。\n",
    )?;
    commit(executable, &merge, "共同祖先：两种冲突夹具")?;
    git(executable, &merge, &["checkout", "-b", "feat/合入"])?;
    fs::write(
        merge.join("src/简单冲突.rs"),
        simple.replace("旧右端", "传入右端"),
    )?;
    fs::write(
        merge.join("src/手动冲突.rs"),
        manual
            .replace("原始标题", "传入标题")
            .replace("原始页脚", "传入分支页脚"),
    )?;
    commit(executable, &merge, "传入分支：右端修改与传入标题")?;
    git(executable, &merge, &["checkout", "main"])?;
    fs::write(
        merge.join("src/简单冲突.rs"),
        simple.replace("旧左端", "本地左端"),
    )?;
    fs::write(
        merge.join("src/手动冲突.rs"),
        manual
            .replace("原始标题", "本地标题")
            .replace("原始页眉", "本地分支页眉"),
    )?;
    commit(executable, &merge, "当前分支：左端修改与本地标题")?;
    fs::write(
        marker,
        "Generated locally by examples/git_plugin_setup.rs; preserve manual acceptance changes.\n",
    )?;
    Ok((browse, merge))
}

/// Configure Git through acknowledged settings Apply, including compare-and-swap values on reruns.
fn configure(session: &Session, namespace: &str, executable: &Path) -> Result<()> {
    let (reply, result) = async_channel::bounded(1);
    session.send(Action::SettingsCatalog {
        project: None,
        reply,
    })?;
    let catalog = receive(result)?;
    let record = catalog
        .installed
        .iter()
        .find(|record| record.release.manifest.identity().namespace() == namespace)
        .context("installed Git package missing")?;
    let owner = catalog
        .scopes
        .get(&ConfigScope::AllProjects)
        .and_then(|scope| scope.plugin(namespace));
    let before = owner
        .and_then(|owner| owner.settings.get("git-path"))
        .map(|value| BTreeMap::from([("git-path".into(), value.clone())]))
        .unwrap_or_default();
    let (reply, result) = async_channel::bounded(1);
    session.send(Action::WriteSettings(
        SettingsWrite::Manifest {
            namespace: namespace.into(),
            digest: record.release.digest.clone(),
            scope: ConfigScope::AllProjects,
            owner_was_absent: owner.is_none(),
            fields: vec![SettingPatch {
                id: "git-path".into(),
                before,
                after: BTreeMap::from([("git-path".into(), json!(executable))]),
                restore_snapshot: false,
            }],
        },
        reply,
    ))?;
    receive(result)?;
    Ok(())
}

/// Install the exact ZIP in a fixed disposable profile and persist both project grants before exit.
fn main() -> Result<()> {
    let root = PathBuf::from(env!("NANOBUG_WORKSPACE_DIR"));
    let archive = std::env::args_os()
        .nth(1)
        .map(PathBuf::from)
        .unwrap_or_else(|| root.join("../nanobug-git-plugin/dist/nanobug-git-plugin.zip"))
        .canonicalize()
        .context("locate built Git ZIP")?;
    let executable = std::env::split_paths(&std::env::var_os("PATH").context("PATH missing")?)
        .map(|directory| directory.join(if cfg!(windows) { "git.exe" } else { "git" }))
        .find(|path| path.is_file())
        .context("installed Git not found on PATH")?;
    let profile = root.join("test-output/git-plugin-release-profile");
    let (browse, merge) = fixtures(
        &executable,
        &root.join("test-output/git-plugin-release-fixtures"),
    )?;
    // Match native project opening: persisted execution grants use the exact root bytes.
    // In particular Windows canonicalization adds the verbatim `\\?\` prefix.
    let browse = browse.canonicalize()?;
    let merge = merge.canonicalize()?;
    let options = || {
        Options::take(
            &mut vec!["--plugin-profile".into(), profile.clone().into_os_string()],
            &root,
        )
    };
    let (session, updates) = Session::start(options()?);
    session.send(Action::ResumePlugins)?;
    session.send(Action::InspectZip(archive.clone()))?;
    let review = wait(&session, |view| view.review.is_some())?
        .review
        .clone()
        .unwrap();
    ensure!(
        review.manifest.id == "git" && review.manifest.name == "Git",
        "Expected Git package"
    );
    ensure!(
        review.manifest.permissions
            == [Permission::ReadProject, Permission::RunTool]
                .into_iter()
                .collect(),
        "Unexpected Git permissions"
    );
    let namespace = review.manifest.identity().namespace();
    let digest = format!("{:x}", Sha256::digest(fs::read(&archive)?));
    session.send(Action::Approve(review.token))?;
    wait(&session, |view| {
        view.installed.iter().any(|record| {
            record.release.manifest.identity().namespace() == namespace
                && record.release.digest == digest
        })
    })?;
    configure(&session, &namespace, &executable)?;
    session.projects(
        Some(1),
        [&browse, &merge]
            .into_iter()
            .enumerate()
            .map(|(index, path)| Project {
                id: index as u64 + 1,
                root: path.clone(),
                document: None,
                open_documents: Vec::new(),
            })
            .collect(),
    );
    for id in [1, 2] {
        session.send(Action::SetProjectExecution(id, true))?;
    }
    wait(&session, |view| {
        [1, 2].into_iter().all(|project| {
            let key = Key {
                namespace: namespace.clone(),
                instance: Instance {
                    project,
                    module: "git".into(),
                },
            };
            view.modules.get(&key) == Some(&State::Ready)
                && view.project_execution.get(&project) == Some(&true)
        }) && view
            .installed
            .iter()
            .any(|record| record.release.digest == digest && !record.pending_takeover)
    })?;
    close(session, updates)?;
    // New project IDs prove that authorization survived Session exit by canonical root.
    let (reopened, updates) = Session::start(options()?);
    reopened.projects(
        Some(11),
        [&browse, &merge]
            .into_iter()
            .enumerate()
            .map(|(index, path)| Project {
                id: index as u64 + 11,
                root: path.clone(),
                document: None,
                open_documents: Vec::new(),
            })
            .collect(),
    );
    wait(&reopened, |view| {
        [11, 12].into_iter().all(|project| {
            let key = Key {
                namespace: namespace.clone(),
                instance: Instance {
                    project,
                    module: "git".into(),
                },
            };
            view.modules.get(&key) == Some(&State::Ready)
                && view.project_execution.get(&project) == Some(&true)
        })
    })?;
    close(reopened, updates)?;
    println!(
        "Profile: {}\nProject: {}\nMergeProject: {}\nGit: {}\nPackage: {}\nPackage SHA-256: {digest}",
        profile.display(),
        browse.display(),
        merge.display(),
        executable.display(),
        archive.display()
    );
    Ok(())
}
