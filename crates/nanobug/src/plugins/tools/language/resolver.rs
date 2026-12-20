//! A formatter may inspect named project files and choose one fixed argv entry.
//! The module owns the file format and discovery order.
use crate::plugins::{
    package::{InstallStore, Release, read_limited, valid_id},
    pipe::Worker,
    query::resolve_prefix,
};
use anyhow::{Context, Result, bail, ensure};
use nanobug_plugin_sdk::{
    language::adapter::{FormatterFile, FormatterResolution, Request},
    profiles::FormatterResolver,
};
use nanobug_plugin_wire::{Reply, Request as Wire};
use serde_json::Value;
use std::{
    collections::BTreeSet,
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Instant,
};

const MAX_FILES: usize = 64;
const MAX_BYTES: u64 = 1024 * 1024;
const MAX_STATE: usize = 4096;

pub(in crate::plugins) enum FormatAdapter {
    Installed {
        store: InstallStore,
        release: Arc<Release>,
        wasm: String,
    },
    Archived {
        store: InstallStore,
        name: &'static str,
    },
}

pub(super) fn valid(config: &FormatterResolver) -> bool {
    let name = &config.filename;
    !name.is_empty()
        && name.len() <= 128
        && !name.contains(['/', '\\', ':'])
        && !name.ends_with(['.', ' '])
        && !name.chars().any(char::is_control)
        && (1..=64).contains(&config.choices.len())
        && config.choices.iter().all(|(key, arg)| {
            valid_id(key)
                && !arg.is_empty()
                && arg.len() <= 1024
                && !arg.chars().any(char::is_control)
        })
}

impl FormatAdapter {
    pub(super) fn resolve(
        self,
        config: &FormatterResolver,
        root: &Path,
        directory: &Path,
        deadline: Instant,
        closed: &AtomicBool,
    ) -> Result<Option<String>> {
        let (wasm, previous, cache) = match self {
            Self::Installed {
                store,
                release,
                wasm,
            } => (
                Some(store.verified_asset(&release, &wasm)?),
                None,
                store.cache_config().ok(),
            ),
            Self::Archived { store, name } => {
                (None, Some(name.to_owned()), store.cache_config().ok())
            }
        };
        let worker = Worker::start("language-adapter", cache.as_deref())?;
        let mut id = 0;
        choose(config, root, directory, |request| {
            ensure!(
                !closed.load(Ordering::Acquire) && Instant::now() < deadline,
                "Formatter request expired"
            );
            id += 1;
            worker.post(Wire::Adapt {
                id,
                wasm: wasm.clone(),
                previous: previous.clone(),
                value: serde_json::to_value(request)?,
            })?;
            let response = worker.wait(deadline.saturating_duration_since(Instant::now()))?;
            ensure!(
                !closed.load(Ordering::Acquire) && Instant::now() < deadline,
                "Formatter request expired"
            );
            match response {
                Reply::Parsed {
                    id: received,
                    value,
                } if id == received => Ok(serde_json::from_value(value)?),
                Reply::Error { message, .. } => bail!("{message}"),
                _ => bail!("Unexpected formatter adapter response"),
            }
        })
    }
}

fn choose(
    config: &FormatterResolver,
    root: &Path,
    directory: &Path,
    mut adapt: impl FnMut(Request) -> Result<FormatterResolution>,
) -> Result<Option<String>> {
    let directory = directory
        .strip_prefix(root)?
        .to_str()
        .context("Invalid formatter path")?
        .replace('\\', "/");
    let mut file = None;
    let mut state = Value::Null;
    let mut seen = BTreeSet::new();
    let mut remaining = MAX_BYTES;
    loop {
        match adapt(Request::Formatter {
            directory: directory.clone(),
            file,
            state,
        })? {
            FormatterResolution::Ready { choice } => {
                return choice
                    .map(|key| {
                        config
                            .choices
                            .get(&key)
                            .cloned()
                            .context("Unknown formatter choice")
                    })
                    .transpose();
            }
            FormatterResolution::Error { message } => {
                bail!("{}", message.chars().take(512).collect::<String>())
            }
            FormatterResolution::Read { path, state: next } => {
                ensure!(
                    path.len() <= 4096
                        && path.rsplit('/').next() == Some(&config.filename)
                        && !path.contains(['\\', ':'])
                        && !path.chars().any(char::is_control)
                        && path
                            .split('/')
                            .all(|s| !s.is_empty() && !s.ends_with(['.', ' '])),
                    "Expected a project-relative formatter configuration path"
                );
                ensure!(
                    seen.len() < MAX_FILES
                        && seen.insert(path.clone())
                        && serde_json::to_vec(&next)?.len() <= MAX_STATE,
                    "Formatter lookup budget exceeded"
                );
                let resolved = resolve_prefix(&root.join(&path))?;
                ensure!(
                    resolved.starts_with(root)
                        && resolved.file_name() == Some(config.filename.as_ref()),
                    "Formatter file outside the allowed project scope"
                );
                let text = if resolved.try_exists()? {
                    ensure!(resolved.is_file(), "Expected a regular formatter file");
                    let bytes = read_limited(&resolved, remaining)?;
                    remaining -= bytes.len() as u64;
                    Some(String::from_utf8(bytes).context("Invalid formatter file encoding")?)
                } else {
                    None
                };
                file = Some(FormatterFile { path, text });
                state = next;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use FormatterResolution::*;
    fn config() -> FormatterResolver {
        FormatterResolver {
            filename: "options.toml".into(),
            choices: [("fast".into(), "--fast".into())].into(),
        }
    }
    #[test]
    fn permits_only_the_requested_basename_and_static_options() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path().canonicalize()?;
        std::fs::write(root.join("options.toml"), "fast")?;
        let result = choose(&config(), &root, &root, |req| match req {
            Request::Formatter { file: None, .. } => Ok(Read {
                path: "options.toml".into(),
                state: 1.into(),
            }),
            Request::Formatter {
                file: Some(file),
                state,
                ..
            } => {
                assert_eq!(state, 1);
                Ok(Ready { choice: file.text })
            }
            _ => unreachable!(),
        })?;
        assert_eq!(result.as_deref(), Some("--fast"));
        assert!(
            choose(&config(), &root, &root, |_| Ok(Ready {
                choice: Some("--arbitrary".into())
            }))
            .is_err()
        );
        for path in [
            "../options.toml",
            "other.txt",
            "sub/../options.toml",
            "/options.toml",
            "C:/options.toml",
            "a\\options.toml",
        ] {
            assert!(
                choose(&config(), &root, &root, |_| Ok(Read {
                    path: path.into(),
                    state: Value::Null
                }))
                .unwrap_err()
                .to_string()
                .contains("project-relative")
            );
        }
        Ok(())
    }

    #[test]
    fn bounded_reads_reject_repeated_and_oversized_files() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path().canonicalize()?;
        let read = |_| {
            Ok(Read {
                path: "options.toml".into(),
                state: Value::Null,
            })
        };
        assert!(
            choose(&config(), &root, &root, read)
                .unwrap_err()
                .to_string()
                .contains("budget")
        );
        std::fs::write(root.join("options.toml"), vec![0; MAX_BYTES as usize + 1])?;
        assert!(
            choose(&config(), &root, &root, read)
                .unwrap_err()
                .to_string()
                .contains("size limit")
        );
        Ok(())
    }
}
