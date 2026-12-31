//! A forced write is approved for the reviewed object and bytes. Another process can
//! replace a file during the review or while a plugin works on the draft.
use super::{SAVE, Workspace};
use nanobug::{
    commands::{CommandResult, Failure, Interaction},
    filesystem::changes::{DiskVersion, FileIdentity, FileObservation},
};
use std::path::{Path, PathBuf};

#[derive(PartialEq, Eq)]
pub(in crate::grid::workspace) struct Overwrite {
    path: PathBuf,
    resolved: PathBuf,
    parent: Option<FileIdentity>,
    identity: Option<FileIdentity>,
    readonly: bool,
    version: DiskVersion,
}

impl Overwrite {
    pub(super) fn capture(path: PathBuf) -> CommandResult<Self> {
        let stale = || Failure::unavailable("stale_path");
        let resolved = path.canonicalize().unwrap_or_else(|_| path.clone());
        let identity = FileIdentity::at(&resolved);
        let parent = resolved.parent().and_then(FileIdentity::at);
        let version = FileObservation::read(path.clone(), 0)
            .result
            .map_err(|_| stale())?
            .version;
        let readonly = version != DiskVersion::Missing
            && path
                .metadata()
                .map_err(|_| stale())?
                .permissions()
                .readonly();
        Ok(Self {
            path,
            resolved,
            parent,
            identity,
            readonly,
            version,
        })
    }

    pub(in crate::grid::workspace) fn unchanged(&self) -> bool {
        Self::capture(self.path.clone()).is_ok_and(|current| *self == current)
    }
}

impl Workspace {
    pub(in crate::grid::workspace) fn review_overwrite(
        &self,
        request: &Interaction,
    ) -> CommandResult<Option<Overwrite>> {
        let review = request.review();
        let args = request.public_arguments();
        if review.id != SAVE.id || !review.missing.is_empty() || args["force"] != true {
            return Ok(None);
        }
        let target = &review.target;
        let path = if let Some(path) = args["path"].as_str() {
            self.projects
                .ordered()
                .find(|project| Some(project.plugin_scope) == target.project)
                .map(|project| project.root.join(Path::new(path)))
        } else {
            self.file_buffer(target)
                .and_then(|buffer| buffer.vim.doc.path.clone())
        };
        path.map(Overwrite::capture).transpose()
    }
}
