//! Native grid-window system: concrete windows, workspace coordination and shared rendering.

mod keymap;
pub(crate) mod render;
pub(crate) mod windows;
mod workspace;

pub(crate) use windows::file_picker::{
    FilePreviewProvider, PluginPreview, PreviewHighlighter, PreviewShortcut,
};
pub(crate) use workspace::{PluginStartup, Workspace, WorkspaceTabs};
