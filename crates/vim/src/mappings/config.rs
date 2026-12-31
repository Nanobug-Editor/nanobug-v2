//! Persist workspace-level Vim definitions and option defaults.

use super::{
    AbbrevMode, Abbreviations, Definitions, InputMappings, KEY_LIMIT, LoadedKeymap, Rule,
    VimOptions, abbreviation_kind, keymap_error,
};
use anyhow::{Result, anyhow, ensure};
use nanobug_app_data::settings;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// Only text abbreviations are persisted.
const MODES: &[AbbrevMode] = &[AbbrevMode::Insert, AbbrevMode::Command];

/// Portable settings stored under `[vim]` after an explicit save.
#[derive(Default, Deserialize, Serialize)]
#[serde(default)]
struct VimConfig {
    /// Default Vim option values for new editors.
    options: VimOptions,
    /// Selected global keymap file, if any.
    #[serde(skip_serializing_if = "Option::is_none")]
    keymap: Option<SavedKeymap>,
    /// Retain the former table name so existing abbreviations continue to load.
    mappings: Vec<SavedDefinition>,
}

/// The selected keymap and the directory where it was configured.
#[derive(Deserialize, Serialize)]
struct SavedKeymap {
    /// Catalog name used by `:set keymap`.
    name: String,
    /// Project root used before looking in the portable catalog.
    directory: PathBuf,
}

/// Unknown modes include obsolete key maps. Skip the entire record, including its RHS.
#[derive(Deserialize, Serialize)]
#[serde(tag = "mode", rename_all = "snake_case")]
enum SavedDefinition {
    InsertAbbrev(SavedAbbreviation),
    CommandAbbrev(SavedAbbreviation),
    #[serde(other)]
    Ignored,
}

#[derive(Deserialize, Serialize)]
struct SavedAbbreviation {
    /// Abbreviated text.
    lhs: String,
    /// User-entered key sequence or expression on the right.
    rhs: String,
    /// Captured leader used for the two sides of this mapping.
    leader: String,
    /// Allow mappings when expanding the right side.
    recursive: bool,
    /// Interpret the right side as an input expression.
    expression: bool,
    /// Definition ordinal used when resolving overlapping prefixes.
    order: u64,
}

impl InputMappings {
    /// Export sourceable global settings and mappings without any buffer-local definitions.
    pub fn ex_configuration_lines(&self) -> Vec<String> {
        let definitions = self.0.read().unwrap();
        let mut lines = definitions.options.ex_export_lines();
        lines.extend(ex_abbreviation_lines(
            &definitions.tables,
            &definitions.options.mapleader,
            false,
        ));
        if !definitions.keymap.name.is_empty() {
            lines.push(format!("set keymap={}", definitions.keymap.name));
        }
        lines
    }

    /// Load definitions from `path` before editors attach to this workspace's mappings.
    pub fn load_config(&self, path: &Path) -> Result<()> {
        let Some(config) = settings::read_vim::<VimConfig>(path)? else {
            return Ok(());
        };
        ensure!(config.options.validate(), "Invalid Vim option value");
        let mut definitions = Definitions {
            options: config.options,
            ..Definitions::default()
        };
        for saved in config.mappings {
            match saved {
                SavedDefinition::InsertAbbrev(value) => {
                    value.install(AbbrevMode::Insert, &mut definitions.tables)?
                }
                SavedDefinition::CommandAbbrev(value) => {
                    value.install(AbbrevMode::Command, &mut definitions.tables)?
                }
                SavedDefinition::Ignored => {}
            }
        }
        let mut keymap_error_message = None;
        if let Some(keymap) = config.keymap {
            match LoadedKeymap::load(&keymap.directory, &keymap.name) {
                Ok(keymap) => definitions.keymap = keymap,
                Err(error) => keymap_error_message = Some(keymap_error(&keymap.name, error)),
            }
        }
        // The native theme installs its palette before portable settings are loaded.
        let mut live = self.0.write().unwrap();
        definitions.highlights = std::mem::take(&mut live.highlights);
        *live = definitions;
        if let Some(error) = keymap_error_message {
            return Err(anyhow!(error));
        }
        Ok(())
    }

    /// Atomically write the current global definitions to `path` without buffer-local state.
    pub fn save_config(&self, path: &Path) -> Result<()> {
        let config = {
            let definitions = self.0.read().unwrap();
            let mut mappings = Vec::new();
            for &mode in MODES {
                mappings.extend(
                    definitions
                        .tables
                        .table(mode)
                        .values()
                        .map(SavedAbbreviation::from_rule)
                        .map(|value| match mode {
                            AbbrevMode::Insert => SavedDefinition::InsertAbbrev(value),
                            AbbrevMode::Command => SavedDefinition::CommandAbbrev(value),
                            _ => unreachable!("only concrete abbreviation modes"),
                        }),
                );
            }
            let keymap = &definitions.keymap;
            VimConfig {
                options: definitions.options.clone(),
                keymap: (!keymap.name.is_empty()).then(|| SavedKeymap {
                    name: keymap.name.clone(),
                    directory: keymap.directory.clone(),
                }),
                mappings,
            }
        };
        settings::save_vim(path, &config)
    }
}

impl super::Vim {
    /// Export only abbreviations local to this buffer.
    pub fn ex_local_abbreviation_lines(&self) -> Vec<String> {
        let leader = self.options.options().mapleader;
        ex_abbreviation_lines(&self.input_maps.local.read().unwrap(), &leader, true)
    }
}

/// Write the supported Ex spelling of each rule in dependency and precedence order.
fn ex_abbreviation_lines(tables: &Abbreviations, leader: &str, local: bool) -> Vec<String> {
    use AbbrevMode::*;
    let mut definitions = Vec::new();
    for &mode in MODES {
        definitions.extend(tables.table(mode).values().map(|rule| (mode, rule)));
    }
    definitions.sort_by_key(|&(_, rule)| rule.order);
    let mut lines = Vec::new();
    let mut active_leader = leader;
    if !local {
        lines.push(leader_command(leader));
    }
    for (mode, rule) in definitions {
        if rule.leader != active_leader {
            lines.push(leader_command(&rule.leader));
            active_leader = &rule.leader;
        }
        let prefix = match mode {
            Insert => "i",
            Command => "c",
            _ => unreachable!("concrete abbreviation mode"),
        };
        let lhs = &rule.lhs;
        let rhs = if rule.expression {
            rule.replacement.clone()
        } else {
            rule.replacement.replace('|', "<Bar>")
        };
        let recurse = if rule.recursive { "" } else { "nore" };
        let scope = if local { "<buffer> " } else { "" };
        let expression = if rule.expression { "<expr> " } else { "" };
        lines.push(format!(
            "{prefix}{recurse}abbrev {scope}{expression}{lhs} {rhs}"
        ));
    }
    if active_leader != leader {
        lines.push(leader_command(leader));
    }
    lines
}

/// Quote a leader string in native Vim expression syntax.
fn leader_command(value: &str) -> String {
    format!("let g:mapleader = '{}'", value.replace('\'', "''"))
}

impl SavedAbbreviation {
    /// Capture the text definition in `rule`.
    fn from_rule(rule: &Rule) -> Self {
        Self {
            lhs: rule.lhs.clone(),
            rhs: rule.replacement.clone(),
            leader: rule.leader.clone(),
            recursive: rule.recursive,
            expression: rule.expression,
            order: rule.order,
        }
    }

    /// Restore one validated abbreviation.
    fn install(self, mode: AbbrevMode, definitions: &mut Abbreviations) -> Result<()> {
        let keys = vec![self.lhs.clone()];
        ensure!(
            !self.lhs.is_empty()
                && self.lhs.len() <= KEY_LIMIT
                && !self.rhs.is_empty()
                && self.rhs.len() <= KEY_LIMIT * 8
                && abbreviation_kind(&self.lhs).is_some(),
            "Invalid saved Vim abbreviation: {}",
            self.lhs
        );
        definitions.order = definitions.order.max(self.order);
        definitions.table_mut(mode).insert(
            keys,
            Rule {
                replacement: self.rhs,
                lhs: self.lhs,
                leader: self.leader,
                defined_at: None,
                recursive: self.recursive,
                expression: self.expression,
                order: self.order,
            },
        );
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Register, Vim};
    use nanobug_document::Document;

    /// Enter an Ex command through the same input path used by an editor.
    fn ex(vim: &mut Vim, register: &mut Register, command: &str) {
        vim.key(":", register);
        vim.paste_text(command, register);
        vim.key("Enter", register);
    }

    /// Preserve abbreviations, options and sibling settings while ignoring retired key maps.
    #[test]
    fn vim_config_reloads_global_definitions_and_preserves_adjacent_settings() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let path = directory.path().join("settings.toml");
        std::fs::write(
            &path,
            r#"# user preferences
[ui]
font_size = 16
[[vim.mappings]]
mode = "normal"
lhs = "<F7>"
rhs = "w"
leader = " "
recursive = false
expression = false
restore_select = false
nowait = false
order = 1
"#,
        )?;
        let maps = InputMappings::default();
        maps.load_config(&path)?;
        let mut register = Register::default();
        register.set_input_mappings(maps.clone());
        let mut vim = Vim::new(Document::new("one two"));
        vim.key("F7", &mut register);
        assert_eq!(vim.doc.cursor, 0);
        ex(&mut vim, &mut register, "iabbrev word global");
        ex(&mut vim, &mut register, "iabbrev <buffer> word local");
        ex(&mut vim, &mut register, "let g:mapleader = ',,'");
        maps.save_config(&path)?;

        let restored = InputMappings::default();
        restored.load_config(&path)?;
        assert_eq!(restored.options().mapleader, ",,");
        assert!(std::fs::read_to_string(&path)?.contains("[ui]\nfont_size = 16"));
        let mut register = Register::default();
        register.set_input_mappings(restored.clone());
        let mut vim = Vim::new(Document::new("one two"));
        vim.text("iword ", &mut register);
        assert_eq!(vim.doc.text, "global one two");
        assert!(!std::fs::read_to_string(&path)?.contains("F7"));
        assert!(
            !restored
                .ex_configuration_lines()
                .iter()
                .any(|line| line.contains("F7"))
        );
        Ok(())
    }
}
