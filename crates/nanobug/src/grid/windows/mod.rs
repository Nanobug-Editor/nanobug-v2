//! Built-in grid windows. Each feature owns its data and derives its own display frames.

pub(crate) mod editor;
pub(in crate::grid) mod file_picker;
pub(crate) mod help;
pub(crate) mod manager;
pub(in crate::grid) mod palette;
pub(in crate::grid) mod project_trust;
pub(in crate::grid) mod settings;
pub(in crate::grid) mod start;
pub(in crate::grid) mod terminal;
pub(in crate::grid) mod vim_menu;

pub(in crate::grid) mod file_conflict;
pub(in crate::grid) mod file_history;
pub(in crate::grid) mod native_panel;
pub(in crate::grid) mod plugin_manager;
pub(in crate::grid) mod plugin_surface;

mod frame;
pub(in crate::grid) use frame::WindowFrame;

pub(in crate::grid) use nanobug::filesystem::PathChange;

#[cfg(test)]
mod tests;
