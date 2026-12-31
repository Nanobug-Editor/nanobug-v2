//! Printable Vim command keys are handled before IME translation; text entry keeps native IME.
use gpui::Keystroke;
use nanobug::shortcuts::bindings::{KeyError, Modifiers as BindingModifiers, Stroke};

/// Resolve a printable ASCII command from native `key`, including shifted punctuation.
/// Letter commands use the key and held Shift because native text also reflects Caps Lock.
/// Control/Alt/system combinations and non-character keys are handled by the native shell.
pub fn normal_character(key: &Keystroke) -> Option<String> {
    let modifiers = key.modifiers;
    if modifiers.control || modifiers.alt || modifiers.platform || modifiers.function {
        return None;
    }
    if let [letter] = key.key.as_bytes()
        && letter.is_ascii_alphabetic()
    {
        let letter = char::from(*letter);
        let command = if modifiers.shift {
            letter.to_ascii_uppercase()
        } else {
            letter.to_ascii_lowercase()
        };
        return Some(command.to_string());
    }
    if let Some(text) = &key.key_char
        && text.len() == 1
        && text.is_ascii()
        && !text.as_bytes()[0].is_ascii_control()
    {
        return Some(text.clone());
    }
    if key.key == "space" {
        return Some(" ".into());
    }
    if key.key.len() != 1 || !key.key.is_ascii() {
        return None;
    }
    stroke(key).ok().map(Stroke::into_string)
}

/// Convert only physical keyboard input. Committed IME text is never parsed as a shortcut.
pub(crate) fn stroke(key: &Keystroke) -> Result<Stroke, KeyError> {
    let m = key.modifiers;
    let mods = BindingModifiers {
        control: m.control,
        alt: m.alt,
        shift: m.shift,
        platform: m.platform,
        function: m.function,
    };
    if m.shift
        && !m.control
        && !m.alt
        && !m.function
        && !m.platform
        && !key
            .key
            .as_bytes()
            .first()
            .is_some_and(u8::is_ascii_alphabetic)
        && let Some(text) = key.key_char.as_deref()
        && text.len() == 1
        && text.as_bytes()[0].is_ascii_punctuation()
    {
        return Stroke::from_platform(text, BindingModifiers::default());
    }
    Stroke::from_platform(&key.key, mods)
}

/// Preserve the legacy registry's system-modifier exclusion while sharing canonical names.
pub(crate) fn chord(key: &Keystroke) -> std::borrow::Cow<'_, str> {
    use std::borrow::Cow;
    let m = key.modifiers;
    if m.platform || m.function {
        return Cow::Borrowed("");
    }
    if !m.shift && !m.alt && !m.control && matches!(key.key.as_bytes(), [b'a'..=b'z' | b'0'..=b'9'])
    {
        return Cow::Borrowed(&key.key);
    }
    stroke(key).map_or(Cow::Borrowed(""), |key| Cow::Owned(key.into_string()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::Modifiers;

    #[test]
    fn native_chords_resolve_to_registered_tokens() {
        use nanobug::shortcuts::{editor, global, manager, vim};
        for (raw, token) in [
            ("ctrl-w", vim::window::PREFIX),
            ("ctrl-r", manager::REDO),
            ("ctrl-alt-home", global::FIRST),
            ("alt-shift-f", global::FULLSCREEN),
            ("ctrl-tab", editor::RECENT),
            ("ctrl-shift-v", global::terminal::PASTE),
            ("shift-enter", vim::normal::SHIFT_ENTER),
            ("shift-f6", global::CURSOR_PREVIOUS),
            ("f8", "F8"),
            ("ctrl-shift-f24", "Ctrl+Shift+F24"),
            ("ctrl-break", "Ctrl+Break"),
            ("ctrl-+", "Ctrl++"),
        ] {
            assert_eq!(chord(&Keystroke::parse(raw).unwrap()), token, "{raw}");
        }
    }

    #[test]
    fn normal_keys_work_without_ime_commits_and_preserve_shifted_commands() {
        for (raw, shift, expected) in [
            ("i", false, "i"),
            ("g", true, "G"),
            (";", true, ":"),
            ("4", true, "$"),
            ("6", true, "^"),
        ] {
            let key = Keystroke {
                key: raw.into(),
                key_char: None,
                modifiers: Modifiers {
                    shift,
                    ..Default::default()
                },
            };
            assert_eq!(normal_character(&key).as_deref(), Some(expected));
        }
        let control = Keystroke {
            key: "r".into(),
            modifiers: Modifiers {
                control: true,
                ..Default::default()
            },
            ..Default::default()
        };
        assert_eq!(normal_character(&control), None);
    }
}
