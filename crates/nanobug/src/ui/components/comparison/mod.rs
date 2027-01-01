//! Shared native comparison composition for built-in features and external plugins.
//!
//! The SDK owns declaration construction; native panels own windows, Vim state and scrolling.

#[allow(unused_imports)]
// Built-in consumers and external plugins share the complete composition API.
pub(crate) use nanobug_plugin_sdk::comparison::{
    ComparisonFooter, ComparisonPane, ComparisonView, three_way, three_way_presentations, two_way,
    two_way_async,
};
