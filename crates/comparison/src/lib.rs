//! Repository-independent text comparison and merge operations.

mod conflict;
mod diff;
mod compact;
pub use compact::{CompactComparison, ComparisonSpan};
mod merge;
mod model;
mod projection;

pub use conflict::{apply_non_conflicting, parse_conflicts, resolve_simple, transform_result};
pub use diff::{ALGORITHM_ID, align, apply_selected, compare, compare_versions};
pub use merge::merge;
pub use model::*;
pub use projection::align_three;
