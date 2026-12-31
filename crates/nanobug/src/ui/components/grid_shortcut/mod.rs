//! Compact access keys shared by grid titles, buttons, menus and prompts.
mod draw;
#[cfg(test)]
mod tests;

use std::borrow::Cow;

#[derive(Clone)]
pub(crate) struct GridShortcut<'a> {
    prefix: Cow<'a, str>,
    legend: Cow<'a, str>,
    suffix: &'a str,
    raised: bool,
    bracketed: bool,
    symbol: &'static str,
    native: Option<&'static str>,
}

impl<'a> GridShortcut<'a> {
    fn plain(caption: &'a str) -> Self {
        Self {
            prefix: Cow::Borrowed(caption),
            legend: Cow::Borrowed(""),
            suffix: "",
            raised: false,
            bracketed: false,
            symbol: "",
            native: None,
        }
    }

    /// A fixed command digit follows the caption, regardless of its translation.
    pub(crate) fn numbered(caption: &'a str, number: usize) -> Self {
        let digit = "0123456789".get(number..=number).unwrap_or("");
        Self {
            legend: Cow::Borrowed(digit),
            raised: true,
            ..Self::plain(caption)
        }
    }

    /// Interpret a single translator-supplied marker. Keep any text after a
    /// parenthesized access key, e.g. a plugin's dynamic scope or value.
    pub(crate) fn localized(caption: &'a str) -> Self {
        let Some((prefix, rest)) = caption.split_once('&') else {
            return Self::plain(caption);
        };
        let Some(letter) = rest
            .get(..1)
            .filter(|s| s.as_bytes()[0].is_ascii_alphanumeric())
        else {
            return Self::plain(caption);
        };
        Self::marked(prefix, letter, &rest[1..])
    }

    fn marked(prefix: &'a str, letter: &'a str, suffix: &'a str) -> Self {
        if let (Some(word), Some(tail)) = (prefix.strip_suffix('('), suffix.strip_prefix(')')) {
            // Older plugins can supply English labels such as "Save(&S)".
            // Reuse the letter already in the word when it exists.
            let word = word.trim_end();
            if tail.is_empty()
                && word.is_ascii()
                && letter.as_bytes()[0].is_ascii_alphabetic()
                && let Some(at) = word
                    .as_bytes()
                    .iter()
                    .position(|ch| ch.eq_ignore_ascii_case(&letter.as_bytes()[0]))
            {
                return Self {
                    legend: Cow::Borrowed(&word[at..at + 1]),
                    suffix: &word[at + 1..],
                    ..Self::plain(&word[..at])
                };
            }
            return Self {
                legend: Cow::Borrowed(letter),
                raised: true,
                suffix: tail,
                ..Self::plain(word)
            };
        }
        Self {
            legend: Cow::Borrowed(letter),
            raised: letter.as_bytes()[0].is_ascii_digit(),
            suffix,
            ..Self::plain(prefix)
        }
    }

    /// Menu entries declare their key separately from the display text. Prefer
    /// an explicit parenthesized key over a coincidental letter in the caption.
    pub(crate) fn menu(caption: &'a str, mnemonic: Option<char>) -> Self {
        let Some(key) = mnemonic else {
            return Self::plain(caption);
        };
        if caption.contains("(&") {
            let marked = Self::localized(caption);
            if marked
                .legend
                .chars()
                .next()
                .is_some_and(|ch| ch.eq_ignore_ascii_case(&key))
            {
                return marked;
            }
        }
        let mut first = None;
        for (start, ch) in caption
            .char_indices()
            .filter(|(_, ch)| ch.eq_ignore_ascii_case(&key))
        {
            let end = start + ch.len_utf8();
            let prefix = &caption[..start];
            let suffix = &caption[end..];
            if prefix.ends_with('(') && suffix.starts_with(')') {
                return Self::marked(prefix, &caption[start..end], suffix);
            }
            first.get_or_insert((start, end));
        }
        if let Some((start, end)) = first {
            return Self::marked(&caption[..start], &caption[start..end], &caption[end..]);
        }
        // A translated label need not contain the ASCII key declared by a plugin.
        if key.is_ascii_alphanumeric() {
            return Self {
                legend: Cow::Owned(key.to_ascii_uppercase().to_string()),
                raised: true,
                ..Self::plain(caption)
            };
        }
        Self::plain(caption)
    }

    /// Decode a legacy localized menu item for the shared menu declaration.
    pub(crate) fn menu_parts(caption: &str) -> (String, Option<char>) {
        let parsed = GridShortcut::localized(caption);
        let key = parsed.legend.chars().next();
        let label = if key.is_some() {
            caption.replacen('&', "", 1)
        } else {
            caption.into()
        };
        (label, key)
    }

    /// A physical key retains its full name and the platform's input token.
    pub(crate) fn physical(
        symbol: &'static str,
        prefix: &'a str,
        legend: &'a str,
        native: &'static str,
    ) -> Self {
        Self {
            symbol,
            legend: Cow::Borrowed(legend),
            native: Some(native),
            ..Self::plain(prefix)
        }
        .button()
    }

    /// Display the effective assignment. A translated access letter keeps its original
    /// typography only while it is still the active shortcut.
    pub(crate) fn assigned(caption: &'a str, key: Option<String>) -> Self {
        let marked = Self::localized(caption);
        let key = key.unwrap_or_default();
        if marked.matches(&key) {
            return marked;
        }
        let mut label = if marked.legend.is_empty() {
            caption.to_owned()
        } else if let Some((word, tail)) = caption.split_once("(&")
            && let Some(rest) = tail
                .get(2..)
                .filter(|_| tail.as_bytes().get(1) == Some(&b')'))
        {
            format!("{word}{rest}")
        } else {
            caption.replacen('&', "", 1)
        };
        if !key.is_empty() && !label.is_empty() {
            label.push(' ');
        }
        Self {
            prefix: Cow::Owned(label),
            legend: Cow::Owned(key),
            ..Self::plain("")
        }
    }

    /// A rebindable command owns its keyboard dispatch. Keep the symbol clickable even if unbound.
    pub(crate) fn assigned_button(symbol: &'static str, key: Option<String>) -> Self {
        let legend = key.unwrap_or_default();
        Self {
            symbol,
            prefix: Cow::Borrowed(if legend.is_empty() { "" } else { " " }),
            legend: Cow::Owned(legend),
            ..Self::plain("")
        }
        .button()
    }

    /// Replace a localized mnemonic with a live assignment, preserving the whole translated title.
    pub(crate) fn assigned_label(caption: &'a str, key: Option<&str>) -> Self {
        Self::assigned(caption, key.map(str::to_owned)).button()
    }

    pub(crate) fn localized_button(caption: &'a str) -> Self {
        Self::localized(caption).button()
    }

    pub(crate) fn button(self) -> Self {
        Self {
            bracketed: true,
            ..self
        }
    }

    /// Keep just the underlined letter in a narrow button bar.
    pub(crate) fn key_only(self) -> Self {
        Self {
            prefix: Cow::Borrowed(""),
            suffix: "",
            raised: false,
            ..self
        }
    }

    /// Visible key text for icon-only controls that position their own legend.
    pub(crate) fn legend(&self) -> &str {
        &self.legend
    }

    pub(crate) fn matches(&self, key: &str) -> bool {
        let binding = self.native.unwrap_or(&self.legend);
        !binding.is_empty() && binding.eq_ignore_ascii_case(key)
    }
}
