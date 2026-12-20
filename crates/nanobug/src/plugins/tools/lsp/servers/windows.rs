//! Merge opt-in saved desktop settings without modifying the editor environment.
use anyhow::{Context, Result};
use nanobug_plugin_sdk::profiles::{LanguageServer, SearchPath};
use std::{
    env,
    ffi::{OsStr, OsString, c_void},
    os::windows::{
        ffi::OsStringExt,
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
    },
    path::Path,
    process::Command,
    ptr,
};
use windows_sys::Win32::{
    Security::{TOKEN_DUPLICATE, TOKEN_QUERY},
    System::{
        Environment::{CreateEnvironmentBlock, DestroyEnvironmentBlock},
        Threading::{GetCurrentProcess, OpenProcessToken},
    },
};

pub(super) fn command(
    root: &Path,
    spec: &LanguageServer,
    settings: &SearchPath,
) -> Result<Command> {
    let keys: Vec<_> = settings
        .variables
        .iter()
        .cloned()
        .chain(std::iter::once("PATH".into()))
        .collect();
    let saved = SavedEnvironment::read(&keys).unwrap_or_default();
    let inherited = env::var_os("PATH").unwrap_or_default();
    let user = saved.values.get("PATH").cloned().unwrap_or_default();
    let mut directories = Vec::new();
    let mut push = |dir: std::path::PathBuf| {
        if dir.is_absolute() && !directories.contains(&dir) {
            directories.push(dir)
        }
    };
    for directory in env::split_paths(&inherited).chain(env::split_paths(&user)) {
        push(directory)
    }
    let mut found = false;
    for (key, subdir) in &settings.directories {
        if let Some(home) = env::var_os(key)
            .filter(|s| !s.is_empty())
            .or_else(|| saved.values.get(key).cloned())
        {
            push(Path::new(&home).join(subdir));
            found = true;
        }
    }
    if !found
        && let Some(dir) = &settings.home_fallback
        && let Some(home) = dirs::home_dir()
    {
        push(home.join(dir))
    }
    let path = directories
        .iter()
        .map(|dir| dir.join(format!("{}.exe", spec.executable)))
        .find(|p| p.is_file())
        .with_context(|| {
            format!(
                "{} is unavailable on the configured search path",
                spec.executable
            )
        })?;
    let mut command = super::super::super::command(&path, root);
    command.env("PATH", env::join_paths(&directories)?);
    for name in &settings.variables {
        if env::var_os(name).is_none_or(|v| v.is_empty())
            && let Some(value) = saved.values.get(name)
        {
            command.env(name, value);
        }
    }
    command.envs(&spec.environment).args(&spec.args);
    Ok(command)
}

#[derive(Default)]
struct SavedEnvironment {
    values: std::collections::BTreeMap<String, OsString>,
}
impl SavedEnvironment {
    fn read(keys: &[String]) -> Option<Self> {
        let mut token = ptr::null_mut();
        // SAFETY: The current process pseudo-handle is valid and token is an output pointer.
        if unsafe {
            OpenProcessToken(
                GetCurrentProcess(),
                TOKEN_QUERY | TOKEN_DUPLICATE,
                &mut token,
            )
        } == 0
        {
            return None;
        }
        // SAFETY: OpenProcessToken succeeded and transferred ownership of the handle.
        let token = unsafe { OwnedHandle::from_raw_handle(token) };
        let mut block = ptr::null_mut();
        // SAFETY: The token stays open, and block is an output pointer.
        if unsafe { CreateEnvironmentBlock(&mut block, token.as_raw_handle(), 0) } == 0 {
            return None;
        }
        let block = EnvironmentBlock(block);
        let mut entry = block.0.cast::<u16>();
        let mut saved = Self::default();
        // SAFETY: Windows provides a UTF-16 sequence of NUL-terminated strings, followed by an
        // extra NUL. The owning block stays alive for the entire scan.
        unsafe {
            while *entry != 0 {
                let mut len = 0;
                while *entry.add(len) != 0 {
                    len += 1;
                }
                let units = std::slice::from_raw_parts(entry, len);
                if let Some(separator) = units.iter().position(|unit| *unit == u16::from(b'=')) {
                    let name = OsString::from_wide(&units[..separator]);
                    let value = &units[separator + 1..];
                    if !value.is_empty()
                        && let Some(key) = keys
                            .iter()
                            .find(|key| name.eq_ignore_ascii_case(OsStr::new(key)))
                    {
                        saved.values.insert(key.clone(), OsString::from_wide(value));
                    }
                }
                entry = entry.add(len + 1);
            }
        }
        Some(saved)
    }
}

/// Own the allocation returned by CreateEnvironmentBlock.
struct EnvironmentBlock(*mut c_void);

impl Drop for EnvironmentBlock {
    fn drop(&mut self) {
        // SAFETY: The pointer came from CreateEnvironmentBlock and is freed exactly once.
        unsafe { DestroyEnvironmentBlock(self.0) };
    }
}
