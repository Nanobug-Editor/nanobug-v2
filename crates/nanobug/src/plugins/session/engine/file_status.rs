//! Fixed file-name decoration providers. No guest event gains native command authority.
use super::*;
use anyhow::{Result, ensure};
use nanobug_plugin_sdk::{files, panel::FileStatus};
use std::{
    collections::HashMap,
    path::{Component, Path},
};

type Colors = HashMap<PathBuf, FileStatus>;
const DELAY: Duration = Duration::from_millis(150);

/// The receiver belongs to exactly one installation, configuration and root.
/// Dropping it discards any result still being computed for the previous scope.
pub(super) struct Job {
    generation: u64,
    settings: [u64; 3],
    root: PathBuf,
    due: Option<Instant>,
    running: Option<mpsc::Receiver<Colors>>,
    cancel: Arc<AtomicBool>,
}

impl Drop for Job {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Release);
    }
}

impl Job {
    pub(super) fn invalidate(&mut self) {
        // A burst gets one refresh. Continuous writes cannot postpone it indefinitely.
        self.due.get_or_insert_with(|| Instant::now() + DELAY);
    }
}

impl Engine {
    pub(super) fn sync_file_status(&mut self) {
        let now = Instant::now();
        let subscriptions = &self.view.file_subscriptions;
        self.file_status_jobs.retain(|key, job| {
            subscriptions.get(key).is_some_and(|watch| {
                job.generation == watch.generation
                    && job.root == watch.root
                    && job.settings == self.config.settings_revision(key.instance.project)
                    && self.trust.decision(&watch.root) == Some(true)
                    && self.records.get(&key.namespace).is_some_and(|record| {
                        record.enabled
                            && record.grants.contains(&Permission::RunTool)
                            && record
                                .release
                                .manifest
                                .file_status
                                .as_ref()
                                .is_some_and(|p| p.module == key.instance.module)
                    })
            })
        });
        let count = self.view.file_statuses.len();
        self.view
            .file_statuses
            .retain(|key, _| self.file_status_jobs.contains_key(key));
        self.changed |= count != self.view.file_statuses.len();
        for (key, watch) in subscriptions {
            let Some(record) = self.records.get(&key.namespace) else {
                continue;
            };
            let manifest = &record.release.manifest;
            let Some(provider) = manifest
                .file_status
                .as_ref()
                .filter(|p| p.module == key.instance.module)
            else {
                continue;
            };
            if !record.enabled
                || !record.grants.contains(&Permission::RunTool)
                || self.trust.decision(&watch.root) != Some(true)
                || self.installation.busy(&key.namespace)
                || self.is_draining(key.instance.project)
            {
                continue;
            }
            let job = self
                .file_status_jobs
                .entry(key.clone())
                .or_insert_with(|| Job {
                    generation: watch.generation,
                    root: watch.root.clone(),
                    settings: self.config.settings_revision(key.instance.project),
                    due: Some(now + DELAY),
                    running: None,
                    cancel: Arc::default(),
                });
            if let Some(rx) = &job.running {
                let values = match rx.try_recv() {
                    Ok(values) => values,
                    Err(mpsc::TryRecvError::Empty) => continue,
                    Err(mpsc::TryRecvError::Disconnected) => Colors::new(),
                };
                job.running = None;
                if self.view.file_statuses.get(key).map(Arc::as_ref) != Some(&values) {
                    self.view
                        .file_statuses
                        .insert(key.clone(), Arc::new(values));
                    self.changed = true;
                }
            }
            if job.due.is_none_or(|due| now < due) {
                continue;
            }
            job.due = None;
            let Some(tool) = manifest.tools.get(&provider.tool) else {
                continue;
            };
            let path = if let Some(setting) = &provider.path_setting {
                let settings = self
                    .config
                    .settings(key.instance.project, &key.namespace, manifest);
                let Some(path) = settings
                    .get(setting)
                    .and_then(|v| v.as_str())
                    .filter(|path| Path::new(path).is_absolute())
                else {
                    continue;
                };
                Some(path.to_owned())
            } else {
                None
            };
            let source = tools::Source {
                store: self.store.clone(),
                record: record.clone(),
                declaration: tool.clone(),
                configured_path: None,
                project: watch.root.clone(),
                closed: job.cancel.clone(),
            };
            let (tx, rx) = mpsc::channel();
            let namespace = key.namespace.clone();
            let name = provider.tool.clone();
            if self.tool_io.submit(move || {
                // Missing repositories are ordinary. Do not send a toast on each file change.
                let _ = tx.send(query(source, namespace, name, path).unwrap_or_default());
            }) {
                job.running = Some(rx);
            } else {
                job.invalidate();
            }
        }
    }
}

fn query(
    source: tools::Source,
    namespace: String,
    tool: String,
    path: Option<String>,
) -> Result<Colors> {
    let executable = source.executable()?;
    let run = tools::Run {
        profile: source.store.state_root().to_owned(),
        namespace,
        tool,
        project: source.project.clone(),
        executable: executable.path().to_owned(),
        args: vec![files::STATUS_ARGUMENT.into()],
        closed: source.closed,
        timeout: Duration::from_secs(10),
    };
    let output =
        tools::execute_input_bounded(run, Some(serde_json::to_string(&path)?), 8 * 1024 * 1024)?;
    ensure!(
        output["code"] == 0 && output["truncated"] == false,
        "Incomplete file status"
    );
    let text = output["stdout"].as_str().context("Missing file status")?;
    resolve(&source.project, serde_json::from_str(text)?)
}

fn resolve(root: &Path, snapshot: files::StatusSnapshot) -> Result<Colors> {
    ensure!(snapshot.len() <= 100_000, "Too many file statuses");
    let mut colors = Colors::with_capacity(snapshot.len());
    for (name, status) in snapshot {
        let path = Path::new(&name);
        ensure!(
            !name.is_empty()
                && name.len() <= 4096
                && !name.contains('\0')
                && path.components().all(|c| matches!(c, Component::Normal(_))),
            "Invalid status path"
        );
        colors.insert(root.join(path), status);
    }
    Ok(colors)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn project_snapshots_are_scoped_and_include_missing_paths() {
        let root = Path::new("project");
        let colors = resolve(root, [("src/中文.rs".into(), FileStatus::Deleted)].into()).unwrap();
        assert_eq!(colors[&root.join("src/中文.rs")], FileStatus::Deleted);
        for name in [
            "",
            "../outside.txt",
            "sub/../../file",
            "/outside",
            "bad\0path",
        ] {
            assert!(resolve(root, [(name.into(), FileStatus::Added)].into()).is_err());
        }
    }
}
