//! File-manager navigation and interaction around shared filesystem transfers.

mod commands;
mod dialog;
mod filter;
mod input;
mod menu;
mod observation;
mod pointer;
mod publication;
mod session;
mod tree;
mod view;

pub(in crate::grid) use commands::Transfer;
pub(in crate::grid) use dialog::{FileRequest, ManagerDialog};
pub(in crate::grid) use filter::TreeFilter;
pub(in crate::grid) use menu::{ManagerAction, ManagerMenu};
use nanobug::filesystem::{FileTransfers, TransferKind};
pub(in crate::grid) use session::ExplorerSnapshot;

use super::PathChange;

use crate::ui::components::grid_view::GridView;
use std::path::PathBuf;
pub(in crate::grid) use tree::{Entry, Explorer};

/// The manager window owns filesystem selection, transfer history and scrolling.
pub(in crate::grid) struct ManagerWindow {
    publication: std::cell::RefCell<publication::TreePublication>,
    /// Lazily expanded tree rooted at the current project.
    tree: Explorer,
    /// Navigation epoch is separate from the tree's content publication revision.
    observation_epoch: std::cell::Cell<(u64, u64)>,
    /// Clipboard and undo history for filesystem pastes.
    transfers: FileTransfers,
    /// Continuous vertical viewport position.
    scroll: GridView,
    /// Repeat count accumulated before a tree motion.
    count: usize,
    /// First pressed path used to recognize double-click activation.
    click: Option<PathBuf>,
}

impl ManagerWindow {
    /// Attach durable file-operation `history` without transferring ownership of Explorer state.
    pub(in crate::grid) fn set_file_history(
        &mut self,
        history: Option<nanobug::filesystem::OperationHistory>,
    ) {
        self.transfers.set_history(history);
    }

    /// Read the initial tree for `project`, with an empty clipboard and transfer history.
    pub(in crate::grid) fn new(project: PathBuf) -> Self {
        Self {
            tree: Explorer::new(project),
            observation_epoch: Default::default(),
            publication: Default::default(),
            transfers: FileTransfers::default(),
            scroll: GridView::default(),
            count: 0,
            click: None,
        }
    }
}
