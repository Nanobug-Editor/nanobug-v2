//! Built-in command registry. Each mode declares its triggers alongside the
//! localized description. Dispatch uses the named triggers; help iterates groups.
//! These are parser tokens, never localized display strings.

/// A command family, in display order, within a single input context.
#[derive(Clone, Copy, Debug)]
pub struct Group {
    pub keys: &'static [&'static str],
    pub description: &'static str,
}

/// Compose a fixed sequence from its parser tokens without runtime allocation.
macro_rules! sequence {
    ($($part:expr),+ $(,)?) => {{
        const LEN: usize = 0 $(+ $part.len())+;
        const BYTES: [u8; LEN] = {
            let mut result = [0; LEN];
            let mut offset = 0;
            $({
                let bytes = $part.as_bytes();
                let mut i = 0;
                while i < bytes.len() {
                    result[offset] = bytes[i];
                    i += 1;
                    offset += 1;
                }
            })+
            assert!(offset == LEN);
            result
        };
        match std::str::from_utf8(&BYTES) { Ok(value) => value, Err(_) => panic!("invalid key sequence") }
    }};
}

/// Declare parser constants and their help rows together. Sequences are composed
/// from the same tokens used by the prefix parser, not parsed from translated UI.
macro_rules! commands {
    ($($desc:literal => [$($action:ident = $key:expr),+ $(,)?]);+ $(;)?) => {
        $($(pub const $action: &str = $key;)+)+
        pub const GROUPS: &[$crate::Group] = &[
            $($crate::Group { keys: &[$($action),+], description: $desc },)+
        ];
    }
}

pub mod editor;
pub mod examples;
pub mod global;
pub mod manager;
pub mod picker;
pub mod vim;

/// Runtime bindings, contexts and key sequences, independent of the host UI.
pub mod bindings;
