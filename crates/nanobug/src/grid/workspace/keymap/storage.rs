//! Errors retain file and position only. TOML parser messages include source excerpts.
use super::{Context, MessageLevel, Window, Workspace, i18n};
use std::{
    fs::File,
    io::{ErrorKind, Read},
    path::{Path, PathBuf},
};

#[derive(Clone, Copy)]
pub(super) struct Change(pub u8);

impl Change {
    pub const SETTINGS: Self = Self(1);
    pub const USER: Self = Self(2);
    pub const PROJECT: Self = Self(4);
    pub const PROFILES: Self = Self(8);
    pub const COMMANDS: Self = Self(32);
    pub const ALL: Self = Self(15 | Self::COMMANDS.0);
    pub const ROOT: Self = Self(16);

    pub fn has(self, group: Self) -> bool {
        self.0 & group.0 != 0
    }
}

pub(super) struct Problem {
    path: PathBuf,
    at: Option<(usize, usize)>,
    message: &'static str,
}

impl Problem {
    pub fn read(path: &Path) -> Self {
        Self {
            path: path.to_owned(),
            at: None,
            message: "shortcut_feedback.read_error",
        }
    }

    pub fn write(path: &Path) -> Self {
        Self {
            path: path.to_owned(),
            at: None,
            message: "shortcut_feedback.write_error",
        }
    }

    pub fn binding(path: &Path, text: &str, index: usize, field: &str) -> Self {
        let offset = toml_edit::ImDocument::parse(text)
            .ok()
            .and_then(|doc| {
                let table = doc.get("bindings")?.as_array_of_tables()?.get(index)?;
                table
                    .get(field)
                    .and_then(|v| v.span())
                    .or_else(|| table.span())
            })
            .map_or(0, |span| span.start);
        Self::invalid(path, text, offset)
    }

    /// Follow the compiler's commands[i].steps[j].args.name path through both inline
    /// tables and arrays of tables. No parser text or operand is retained in the toast.
    pub fn composite(path: &Path, text: &str, field: Option<&str>) -> Self {
        let offset = toml_edit::ImDocument::parse(text)
            .ok()
            .and_then(|doc| {
                let mut item = doc.as_item();
                let path = field?.split('@').next()?;
                for part in path.split('.') {
                    let (key, index) = match part.split_once('[') {
                        Some((key, number)) => {
                            (key, Some(number.strip_suffix(']')?.parse::<usize>().ok()?))
                        }
                        None => (part, None),
                    };
                    let Some(child) = item.get(key) else { break };
                    item = child;
                    if let Some(index) = index {
                        let Some(child) = item.get(index) else { break };
                        item = child;
                    }
                }
                item.span()
            })
            .map_or(0, |span| span.start);
        Self::invalid(path, text, offset)
    }

    pub fn invalid(path: &Path, text: &str, offset: usize) -> Self {
        let before = &text[..text.floor_char_boundary(offset)];
        let line = before.bytes().filter(|&b| b == b'\n').count() + 1;
        let column = before.rsplit('\n').next().unwrap_or("").chars().count() + 1;
        Self {
            path: path.to_owned(),
            at: Some((line, column)),
            message: "shortcut_feedback.invalid_file",
        }
    }
}

pub(super) const LIMIT: u64 = 2 * 1024 * 1024;

pub(super) fn read<T: serde::de::DeserializeOwned>(
    path: &Path,
    validate: impl FnOnce(&T, &str) -> Result<(), Problem>,
) -> Result<Option<T>, Problem> {
    let file = match File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err(Problem::read(path)),
    };
    let mut text = String::new();
    file.take(LIMIT + 1)
        .read_to_string(&mut text)
        .map_err(|_| Problem::read(path))?;
    if text.len() as u64 > LIMIT {
        return Err(Problem::read(path));
    }
    let doc = toml::from_str(&text)
        .map_err(|error| Problem::invalid(path, &text, error.span().map_or(0, |s| s.start)))?;
    validate(&doc, &text)?;
    Ok(Some(doc))
}

impl Workspace {
    pub(super) fn report_keymap_errors(
        &mut self,
        errors: Vec<Problem>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        for error in errors {
            let mut location = self
                .keymap
                .config
                .data
                .as_ref()
                .and_then(|root| error.path.strip_prefix(root).ok())
                .unwrap_or(&error.path)
                .display()
                .to_string();
            if let Some((line, col)) = error.at {
                location.push_str(&format!(":{line}:{col}"));
            }
            self.show_notice(
                MessageLevel::Warning,
                i18n::format(error.message, &[("location", &location)]),
                window,
                cx,
            );
        }
    }
}
