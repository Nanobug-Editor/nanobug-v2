//! Host contracts for plugin packages, execution, and editor services.

pub mod completion;
mod credentials;
pub mod drawing;
pub mod edits;
pub mod executable_setting;
pub mod file_operations;
pub mod keymaps;
pub mod package;
mod pipe;
pub mod preview;
pub mod profiles;
mod project_settings;
mod query;
mod safe_path;
pub use query::project_path;
pub mod session;
mod tools;
