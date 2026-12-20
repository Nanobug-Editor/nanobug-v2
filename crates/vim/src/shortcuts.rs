//! Localized operations and concrete sequences shown by editor shortcut help.

/// One localized description and an example of the editor's modal input.
pub struct Example {
    /// Translation key for the heading, detail and example result, separated by newlines.
    pub description: &'static str,
    /// Example keys in order, with quoted literal input and + for held modifiers.
    pub keys: &'static str,
}

pub(super) use nanobug_shortcuts::examples::{CATALOG, NAMED_KEYS};

/// Find the example for a printable command, a named key or a completed sequence.
pub fn example(command: &str) -> Option<Example> {
    CATALOG
        .iter()
        .chain(NAMED_KEYS)
        .find_map(|&(key, description, keys)| {
            (key == command).then_some(Example { description, keys })
        })
}

/// Find a complete example starting with an incomplete `prefix`.
pub fn continuation(prefix: &str) -> Option<&'static str> {
    CATALOG.iter().find_map(|&(key, _, _)| {
        (key.len() > prefix.len() && key.starts_with(prefix)).then_some(key)
    })
}

/// Default keys, localization identifiers and examples used by shortcut browsers.
pub fn examples() -> impl Iterator<Item = (&'static str, &'static str, &'static str)> {
    CATALOG.iter().chain(NAMED_KEYS).copied()
}

/// Prefixes and their grouped continuations, including motions and text objects.
pub fn groups() -> impl Iterator<Item = (&'static str, &'static [super::Continuation])> {
    super::hint::shortcut_groups()
}
