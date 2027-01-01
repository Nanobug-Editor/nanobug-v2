//! 本机程序路径设置的显式、单次检测；不安装程序、不改写配置。

use crate::filesystem::display_path;
use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeSet,
    io::{Read, Seek},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{Duration, Instant},
};

/// 包作者声明的版本探测契约；参数不经过 shell。
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ExecutableSetting {
    /// PATH 中的程序名，不允许目录或参数。
    pub name: String,
    /// 用于只读版本检查的固定参数。
    pub version_args: Vec<String>,
    /// 成功标准输出必须以此非空前缀开始。
    pub version_prefix: String,
    /// 可选的 Windows 已安装程序相对目录，排在 PATH 之后。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub windows_search: Option<nanobug_plugin_sdk::native_tools::WindowsSearch>,
}

impl ExecutableSetting {
    /// 安装时验证元数据；只有关联已声明工具的字符串字段可使用此契约。
    pub(super) fn check_declaration(&self) -> Result<()> {
        ensure!(
            !self.name.is_empty()
                && self.name.len() <= 80
                && self
                    .name
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || b"._-".contains(&byte)),
            "Executable name must be a simple program name"
        );
        ensure!(
            !self.version_prefix.is_empty()
                && self.version_prefix.len() <= 256
                && !self.version_prefix.contains(['\0', '\n', '\r']),
            "Invalid executable version prefix"
        );
        if let Some(search) = &self.windows_search {
            ensure!(
                search.directories.len() <= 8,
                "Too many executable search directories"
            );
            for dir in &search.directories {
                super::package::portable_path(dir)?;
            }
        }
        super::tools::check_args(&self.version_args)
    }

    /// 后台验证用户明确选择的程序，返回可展示的版本行；无效或超时不返回成功。
    pub fn validate(&self, path: &Path) -> Result<String> {
        self.check_declaration()?;
        ensure!(
            path.is_absolute() && path.is_file(),
            "Executable path is not an existing absolute file: {}",
            display_path(path)
        );
        let mut stdout = tempfile::tempfile()?;
        let mut stderr = tempfile::tempfile()?;
        let mut command = Command::new(path);
        command
            .args(&self.version_args)
            .stdin(Stdio::null())
            .stdout(stdout.try_clone()?)
            .stderr(stderr.try_clone()?);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(0x0800_0000);
        }
        let mut child = command
            .spawn()
            .with_context(|| format!("Cannot run {}", display_path(path)))?;
        let started = Instant::now();
        let status = loop {
            if let Some(status) = child.try_wait()? {
                break status;
            }
            if started.elapsed() >= Duration::from_secs(5)
                || stdout.metadata()?.len() > 16 * 1024
                || stderr.metadata()?.len() > 16 * 1024
            {
                let _ = child.kill();
                let _ = child.wait();
                bail!("Executable version check timed out or exceeded its output limit");
            }
            std::thread::sleep(Duration::from_millis(10));
        };
        ensure!(
            stdout.metadata()?.len() <= 16 * 1024 && stderr.metadata()?.len() <= 16 * 1024,
            "Executable version output exceeded its limit"
        );
        stdout.rewind()?;
        stderr.rewind()?;
        let mut out = String::new();
        let mut error = String::new();
        stdout
            .read_to_string(&mut out)
            .context("Executable version is not UTF-8")?;
        stderr
            .read_to_string(&mut error)
            .context("Executable error is not UTF-8")?;
        ensure!(
            status.success(),
            "Executable version check failed ({:?}): {}",
            status.code(),
            error.trim()
        );
        let version = out.lines().next().unwrap_or_default().trim();
        ensure!(
            version.starts_with(&self.version_prefix),
            "Expected {} version output, received: {}",
            self.name,
            version
        );
        Ok(version.to_owned())
    }

    /// 仅在用户触发时搜索 PATH 和常见安装位置；第一个通过版本检查的候选胜出。
    pub fn detect(&self) -> Result<(PathBuf, String)> {
        let path = std::env::var_os("PATH").unwrap_or_default();
        let directories = std::env::split_paths(&path).take(256);
        #[cfg(windows)]
        let directories = {
            let mut directories: Vec<_> = directories.collect();
            self.check_declaration()?;
            if let Some(search) = self.windows_search.as_ref() {
                for key in ["ProgramFiles", "ProgramFiles(x86)", "LOCALAPPDATA"] {
                    if let Some(root) = std::env::var_os(key) {
                        let root = PathBuf::from(root);
                        if root.is_absolute() {
                            directories.extend(search.directories.iter().map(|dir| root.join(dir)));
                        }
                    }
                }
            }
            directories
        };
        self.detect_in(directories)
    }

    /// 对调用者提供的候选目录执行同一探测流程，便于受限环境精确限定搜索范围。
    pub fn detect_in(
        &self,
        directories: impl IntoIterator<Item = PathBuf>,
    ) -> Result<(PathBuf, String)> {
        self.check_declaration()?;
        let filename = if cfg!(windows) && !self.name.to_ascii_lowercase().ends_with(".exe") {
            format!("{}.exe", self.name)
        } else {
            self.name.clone()
        };
        let mut seen = BTreeSet::new();
        let deadline = Instant::now() + Duration::from_secs(10);
        for directory in directories.into_iter().take(272) {
            if Instant::now() >= deadline {
                break;
            }
            let candidate = directory.join(&filename);
            if candidate.is_absolute()
                && candidate.is_file()
                && seen.insert(candidate.clone())
                && let Ok(version) = self.validate(&candidate)
            {
                return Ok((candidate, version));
            }
        }
        bail!(
            "No installed {} executable passed the version check",
            self.name
        )
    }
}
