use std::{fmt, str::FromStr};

#[derive(Clone, Copy, Default, Debug, Eq, PartialEq)]
pub struct Modifiers {
    pub control: bool,
    pub alt: bool,
    pub shift: bool,
    pub platform: bool,
    pub function: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyError(pub &'static str);

impl fmt::Display for KeyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.0)
    }
}
impl std::error::Error for KeyError {}

/// Normalized physical chord. Bare ASCII capitals denote Shift, not Caps Lock.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Stroke(String);

impl Stroke {
    pub fn from_platform(raw: &str, mods: Modifiers) -> Result<Self, KeyError> {
        let mut name = String::with_capacity(raw.len() + 12);
        let modified = mods.control || mods.alt || mods.platform || mods.function;
        for (down, label) in [
            (mods.control, "Ctrl+"),
            (mods.alt, "Alt+"),
            (mods.platform, "Meta+"),
            (mods.function, "Fn+"),
        ] {
            if down {
                name.push_str(label);
            }
        }
        let mut chars = raw.chars();
        if let Some(c) = chars.next()
            && chars.next().is_none()
            && !c.is_whitespace()
            && !c.is_control()
        {
            let c = if mods.shift && !modified {
                shifted(c)
            } else {
                if mods.shift {
                    name.push_str("Shift+");
                }
                c.to_ascii_lowercase()
            };
            name.push(c);
        } else {
            if mods.shift {
                name.push_str("Shift+");
            }
            if let Some(n) = raw
                .strip_prefix(['F', 'f'])
                .and_then(|s| s.parse::<u8>().ok())
                .filter(|n| (1..=24).contains(n))
            {
                name.push('F');
                name.push_str(&n.to_string());
            } else {
                let raw = match raw.to_ascii_lowercase().as_str() {
                    " " => "Space",
                    "esc" => "Escape",
                    "return" => "Enter",
                    "contextmenu" => "Menu",
                    _ => raw,
                };
                name.push_str(
                    [
                        "Space",
                        "Escape",
                        "Enter",
                        "Tab",
                        "Up",
                        "Down",
                        "Left",
                        "Right",
                        "Home",
                        "End",
                        "PageUp",
                        "PageDown",
                        "Backspace",
                        "Delete",
                        "Insert",
                        "Menu",
                        "Back",
                        "Forward",
                        "Break",
                        "Pause",
                    ]
                    .into_iter()
                    .find(|key| key.eq_ignore_ascii_case(raw))
                    .ok_or(KeyError("unknown_key"))?,
                );
            }
        }
        Ok(Self(name))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
    pub fn into_string(self) -> String {
        self.0
    }
    pub fn printable(&self) -> bool {
        self.0 == "Space" || self.0.chars().count() == 1
    }
}

fn shifted(c: char) -> char {
    const RAW: &str = "1234567890-=[]\\;',./\x60";
    const SHIFT: &str = "!@#$%^&*()_+{}|:\"<>?~";
    RAW.find(c)
        .map_or_else(|| c.to_ascii_uppercase(), |i| SHIFT.as_bytes()[i] as char)
}

impl FromStr for Stroke {
    type Err = KeyError;

    fn from_str(mut token: &str) -> Result<Self, Self::Err> {
        if token.eq_ignore_ascii_case("<Leader>") || token.eq_ignore_ascii_case("Leader") {
            return Ok(Self("<Leader>".into()));
        }
        let mut mods = Modifiers::default();
        while token != "+"
            && let Some((modifier, rest)) = token.split_once('+')
        {
            let flag = match modifier.to_ascii_lowercase().as_str() {
                "ctrl" | "control" => &mut mods.control,
                "alt" | "option" => &mut mods.alt,
                "shift" => &mut mods.shift,
                "meta" | "cmd" | "win" | "super" => &mut mods.platform,
                "fn" => &mut mods.function,
                _ => return Err(KeyError("invalid_modifier")),
            };
            if std::mem::replace(flag, true) {
                return Err(KeyError("duplicate_modifier"));
            }
            token = rest;
        }
        if mods == Modifiers::default() && matches!(token.as_bytes(), [b'A'..=b'Z']) {
            mods.shift = true;
        }
        Self::from_platform(token, mods)
    }
}

impl fmt::Display for Stroke {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// A non-empty, whitespace-delimited sequence. Use Space for a literal space.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Sequence(pub(super) Vec<Stroke>);

impl std::borrow::Borrow<[Stroke]> for Sequence {
    fn borrow(&self) -> &[Stroke] {
        self.strokes()
    }
}

impl Sequence {
    pub fn strokes(&self) -> &[Stroke] {
        &self.0
    }

    pub fn strip_prefix(&self, prefix: &Self) -> Option<Self> {
        let rest = self.strokes().strip_prefix(prefix.strokes())?;
        (!rest.is_empty()).then(|| Self(rest.to_vec()))
    }
}

impl FromStr for Sequence {
    type Err = KeyError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let strokes = text
            .split_whitespace()
            .map(str::parse)
            .collect::<Result<Vec<_>, _>>()?;
        if strokes.is_empty() {
            return Err(KeyError("empty_sequence"));
        }
        Ok(Self(strokes))
    }
}

impl fmt::Display for Sequence {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (i, key) in self.0.iter().enumerate() {
            if i > 0 {
                f.write_str(" ")?;
            }
            key.fmt(f)?;
        }
        Ok(())
    }
}
