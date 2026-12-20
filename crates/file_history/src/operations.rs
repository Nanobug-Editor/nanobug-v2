//! Bounded editable-text history; binary/large files and private/Git storage are excluded.

use crate::{ChangeInput, ChangeSetInput, HistoryEntry, HistorySource, HistoryStore};
use anyhow::{Context, Result, ensure};
use nanobug_filesystem::display_path;
use nanobug_filesystem::{
    HistoryOperation, TransferHistory, is_repository_metadata, is_transfer_staging,
};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs,
    io::Read,
    path::{Path, PathBuf},
    sync::Arc,
};

/// Match the editor's UTF-8 text ceiling without truncating larger files.
const MAX_FILE_BYTES: u64 = nanobug_filesystem::MAX_TEXT_FILE_BYTES as u64;
/// Bound grouped original bytes and metadata; larger operations must be split before destruction.
const MAX_OPERATION_BYTES: u64 = 64 * 1024 * 1024;
/// Protect against trees containing arbitrarily many empty files.
const MAX_OPERATION_FILES: usize = 10_000;

/// Caller-supplied history store and project scope, independent of windows or the workspace.
#[derive(Clone)]
pub struct OperationHistory {
    /// Installation-owned durable object and operation store.
    store: Arc<HistoryStore>,
    /// Project identity retained even when a browser operation crosses directory boundaries.
    scope: PathBuf,
    /// Open project scopes used by the file picker when a transfer crosses project boundaries.
    roots: Vec<PathBuf>,
}

/// A declared operation with exact source bytes captured before any removal or move.
struct PreparedOperation {
    /// Visible operation; no temporary staging paths are recorded.
    operation: HistoryOperation,
    /// Bounded original bytes remain owned until completion even if another writer prunes the store.
    before: Vec<PreparedFile>,
    /// Original project lineage; cross-project moves do not merge independent project identities.
    source_scope: PathBuf,
    /// Destination project receives a separate snapshot when its scope differs from the source.
    destination_scope: PathBuf,
}

/// A verified durable baseline plus its bounded working copy during the filesystem operation.
struct PreparedFile {
    /// Publication verified before the destructive action begins.
    entry: HistoryEntry,
    /// Exact original bytes; finishing must not reread an entry that retention can evict.
    bytes: Vec<u8>,
}

/// Durable pre-operation backup followed by one grouped record of confirmed successful effects.
pub struct PreparedHistory {
    /// Store and scope selected before the operation started.
    owner: OperationHistory,
    /// User-visible action name shared by every successfully recorded file.
    label: String,
    /// Stable operation positions used by partial-batch callers.
    operations: Vec<PreparedOperation>,
    /// Unsupported large/binary files are reported without claiming they were backed up.
    excluded: usize,
}

impl TransferHistory for OperationHistory {
    type Prepared = PreparedHistory;

    fn prepare_transfer(
        &self,
        operations: &[HistoryOperation],
        label: &str,
    ) -> Result<PreparedHistory> {
        self.prepare(operations, label)
    }

    fn finish_transfer(prepared: PreparedHistory) -> Result<()> {
        prepared.finish_all()
    }
}

impl OperationHistory {
    /// Attach `store` to operations belonging to `scope`; neither value depends on the current directory.
    pub fn new(store: Arc<HistoryStore>, scope: PathBuf) -> Self {
        Self {
            store,
            scope,
            roots: Vec::new(),
        }
    }

    /// Supply open project `roots` for longest-prefix scope selection across browser transfers.
    pub fn with_roots(mut self, roots: Vec<PathBuf>) -> Self {
        self.roots = roots;
        self
    }

    /// Keep paths inside their longest known project, otherwise use an independent containing directory.
    fn scope_for(&self, path: &Path) -> PathBuf {
        self.roots
            .iter()
            .chain(std::iter::once(&self.scope))
            .filter(|root| path.starts_with(root))
            .max_by_key(|root| root.components().count())
            .cloned()
            .unwrap_or_else(|| path.parent().unwrap_or(path).to_owned())
    }

    /// Persist eligible source bytes before executing `operations`, annotated with `label`.
    /// UTF-8 text with optional BOM and no NUL is supported up to 64 MiB per file and per batch.
    /// A failure is returned before destructive work begins; failed operations leave only valid baselines.
    pub fn prepare(&self, operations: &[HistoryOperation], label: &str) -> Result<PreparedHistory> {
        let mut prepared = Vec::with_capacity(operations.len());
        let (mut bytes_total, mut files_total, mut excluded) = (0_u64, 0_usize, 0_usize);
        for operation in operations {
            let path = match operation {
                HistoryOperation::Create(path) | HistoryOperation::Delete(path) => path,
                HistoryOperation::Move { from, .. } => from,
            };
            let source_scope = self.scope_for(path);
            let destination_scope = match operation {
                HistoryOperation::Move { to, .. } => self.scope_for(to),
                _ => source_scope.clone(),
            };
            let copies = if source_scope == destination_scope {
                1
            } else {
                2
            };
            let files = self.files(
                path,
                MAX_OPERATION_BYTES - bytes_total,
                MAX_OPERATION_FILES - files_total,
                &mut excluded,
            )?;
            let mut before = Vec::with_capacity(files.len());
            for (path, bytes) in files {
                bytes_total += bytes.len() as u64 * copies;
                files_total += copies as usize;
                ensure!(
                    bytes_total <= MAX_OPERATION_BYTES && files_total <= MAX_OPERATION_FILES,
                    "本次文件操作超过本地历史的 64 MiB / 10000 文件预算，请拆分后重试"
                );
                let entry = self
                    .store
                    .capture(
                        &source_scope,
                        &path,
                        &bytes,
                        HistorySource::Baseline,
                        Some(&format!("{label} · 操作前")),
                    )
                    .context("无法保存文件操作前的本地历史，尚未执行文件操作")?;
                let entry = match entry {
                    Some(entry) => entry,
                    None => {
                        let object = format!("{:x}", Sha256::digest(&bytes));
                        self.store
                            .list_file(&source_scope, &path)?
                            .into_iter()
                            .find(|entry| entry.object == object)
                            .context("操作前的本地历史版本已失效")?
                    }
                };
                before.push(PreparedFile { entry, bytes });
            }
            prepared.push(PreparedOperation {
                operation: operation.clone(),
                before,
                source_scope,
                destination_scope,
            });
        }
        // A restrictive policy must not silently prune an earlier baseline from this same batch.
        for operation in &prepared {
            for file in &operation.before {
                self.store
                    .read(&file.entry)
                    .context("操作前备份未能完整保留，请缩小文件操作范围")?;
            }
        }
        Ok(PreparedHistory {
            owner: self.clone(),
            label: label.into(),
            operations: prepared,
            excluded,
        })
    }

    /// Read regular files beneath `path`, excluding links, the history store, and private transfer stashes.
    fn files(
        &self,
        path: &Path,
        bytes: u64,
        count: usize,
        excluded: &mut usize,
    ) -> Result<BTreeMap<PathBuf, Vec<u8>>> {
        let mut files = BTreeMap::new();
        let mut remaining = bytes;
        self.collect(path, &mut files, &mut remaining, count, excluded)?;
        Ok(files)
    }

    /// Traverse a single `path` into `files` without following Windows reparse points or symbolic links.
    fn collect(
        &self,
        path: &Path,
        files: &mut BTreeMap<PathBuf, Vec<u8>>,
        remaining: &mut u64,
        count: usize,
        excluded: &mut usize,
    ) -> Result<()> {
        if self.store.is_storage_path(path)
            || is_repository_metadata(path)
            || is_transfer_staging(path)
        {
            return Ok(());
        }
        let metadata = match fs::symlink_metadata(path) {
            Ok(metadata) => metadata,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(error) => {
                return Err(error)
                    .with_context(|| format!("Read history source {}", display_path(path)));
            }
        };
        if metadata.file_type().is_symlink() {
            return Ok(());
        }
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt;
            if metadata.file_attributes() & 0x400 != 0 {
                return Ok(());
            }
        }
        if metadata.is_dir() {
            for entry in fs::read_dir(path)? {
                self.collect(&entry?.path(), files, remaining, count, excluded)?;
            }
        } else if metadata.is_file() {
            if metadata.len() > MAX_FILE_BYTES {
                *excluded += 1;
                return Ok(());
            }
            let mut bytes = Vec::with_capacity(metadata.len() as usize);
            fs::File::open(path)?
                .take(MAX_FILE_BYTES + 1)
                .read_to_end(&mut bytes)?;
            if bytes.len() as u64 > MAX_FILE_BYTES
                || bytes.contains(&0)
                || std::str::from_utf8(&bytes).is_err()
            {
                *excluded += 1;
                return Ok(());
            }
            ensure!(
                bytes.len() as u64 <= *remaining && files.len() < count,
                "本次文件操作超过本地历史的 64 MiB / 10000 文件预算，请拆分后重试"
            );
            *remaining -= bytes.len() as u64;
            files.insert(path.to_owned(), bytes);
        }
        Ok(())
    }
}

impl PreparedHistory {
    /// Record only `successful` operation indices after their filesystem changes are confirmed.
    /// Callers report an error as a history warning, because the filesystem operation already happened.
    pub fn finish(mut self, successful: &[usize]) -> Result<()> {
        let mut groups: BTreeMap<PathBuf, Vec<ChangeInput>> = BTreeMap::new();
        let mut count = 0;
        let mut bytes_total = 0_u64;
        let mut excluded = self.excluded;
        for &index in successful {
            let operation = self
                .operations
                .get_mut(index)
                .context("Invalid history operation index")?;
            match &operation.operation {
                HistoryOperation::Create(path) => {
                    let files = self.owner.files(
                        path,
                        MAX_OPERATION_BYTES - bytes_total,
                        MAX_OPERATION_FILES - count,
                        &mut excluded,
                    )?;
                    bytes_total += files.values().map(|bytes| bytes.len() as u64).sum::<u64>();
                    count += files.len();
                    groups
                        .entry(operation.destination_scope.clone())
                        .or_default()
                        .extend(
                            files
                                .into_iter()
                                .map(|(path, bytes)| ChangeInput::snapshot(path, bytes)),
                        );
                }
                HistoryOperation::Delete(_) => {
                    for file in std::mem::take(&mut operation.before) {
                        bytes_total += file.bytes.len() as u64;
                        ensure!(
                            bytes_total <= MAX_OPERATION_BYTES && count < MAX_OPERATION_FILES,
                            "文件操作已完成，但本地历史发布超过预算"
                        );
                        count += 1;
                        groups
                            .entry(operation.source_scope.clone())
                            .or_default()
                            .push(ChangeInput::deleted(file.entry.path, file.bytes));
                    }
                }
                HistoryOperation::Move { from, to } => {
                    let files = self.owner.files(
                        to,
                        MAX_OPERATION_BYTES - bytes_total,
                        MAX_OPERATION_FILES - count,
                        &mut excluded,
                    )?;
                    for (path, bytes) in files {
                        let cross_scope = operation.source_scope != operation.destination_scope;
                        bytes_total += bytes.len() as u64 * if cross_scope { 2 } else { 1 };
                        count += if cross_scope { 2 } else { 1 };
                        ensure!(
                            bytes_total <= MAX_OPERATION_BYTES && count <= MAX_OPERATION_FILES,
                            "文件操作已完成，但本地历史发布超过预算"
                        );
                        let original = if path == *to {
                            from.clone()
                        } else {
                            from.join(path.strip_prefix(to)?)
                        };
                        ensure!(
                            original != path,
                            "History move must change its visible path"
                        );
                        if cross_scope {
                            groups
                                .entry(operation.destination_scope.clone())
                                .or_default()
                                .push(ChangeInput::snapshot(&path, bytes.clone()));
                        }
                        groups
                            .entry(operation.source_scope.clone())
                            .or_default()
                            .push(ChangeInput::moved(original, path, bytes));
                    }
                }
            }
        }
        for (scope, changes) in groups {
            self.owner
                .store
                .commit(ChangeSetInput {
                    scope,
                    source: HistorySource::FileOperation,
                    label: Some(self.label.clone()),
                    timestamp_ms: None,
                    changes,
                })
                .context("文件操作已完成，但本地历史记录失败")?;
        }
        ensure!(
            excluded == 0,
            "文件操作已完成；部分大文件或二进制文件不在本地历史记录范围内"
        );
        Ok(())
    }

    /// Publish a fully successful transaction with every prepared visible operation in one change set.
    pub fn finish_all(self) -> Result<()> {
        let successful = (0..self.operations.len()).collect::<Vec<_>>();
        self.finish(&successful)
    }
}
