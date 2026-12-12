//! Document and editing models plus deterministic animation, without native window ownership.

pub mod animation;
pub mod app_data;
pub mod document;
pub mod filesystem;
pub mod file_history;
/// Shared two-way comparison and three-way merge models, also available to external plugins.
pub use nanobug_comparison as comparison;
pub mod comparison_service;
pub mod i18n;
#[path = "ui/path.rs"]
pub mod path;
pub mod plugins;
pub mod syntax;
pub mod vim;
