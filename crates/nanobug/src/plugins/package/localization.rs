//! Resolve package-authored captions without changing canonical names, IDs or setting values.

use super::{CommandDecl, Manifest, Release, SettingDecl, Translation};

impl Manifest {
    /// Pick each nonempty translation independently, then English, then canonical text.
    fn translated<'a>(
        &'a self,
        language: &str,
        select: impl Fn(&'a Translation) -> Option<&'a str>,
    ) -> Option<&'a str> {
        [language, "en"].into_iter().find_map(|language| {
            select(self.translations.get(language)?).filter(|text| !text.trim().is_empty())
        })
    }

    /// Resolve display name and description while keeping installation identity unchanged.
    pub fn display(&self, language: &str) -> (&str, &str) {
        (
            self.translated(language, |text| Some(&text.name))
                .unwrap_or(&self.name),
            self.translated(language, |text| Some(&text.description))
                .unwrap_or(&self.description),
        )
    }

    /// Resolve a declared setting's captions; its ID, defaults and current value stay untouched.
    pub fn setting_display<'a>(
        &'a self,
        id: &str,
        setting: &'a SettingDecl,
        language: &str,
    ) -> (&'a str, &'a str) {
        (
            self.translated(language, |text| Some(&text.settings.get(id)?.title))
                .unwrap_or(&setting.title),
            self.translated(language, |text| Some(&text.settings.get(id)?.description))
                .unwrap_or(&setting.description),
        )
    }
}

impl Release {
    /// Share command captions between the module list, settings and shortcut dispatch UI.
    /// Keymap captions take precedence, then manifest translations, then the declared title.
    pub fn command_title<'a>(&'a self, command: &'a CommandDecl, language: &str) -> &'a str {
        let fallback = self
            .manifest
            .translated(language, |text| {
                text.commands.get(&command.id).map(String::as_str)
            })
            .unwrap_or(&command.title);
        self.command_mapping(&command.id)
            .map_or(fallback, |mapping| mapping.title(language, fallback))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn command_captions_share_fallbacks_with_keymaps_without_changing_dispatch() {
        let mut release: Release = serde_json::from_value(json!({
            "manifest": {
                "name": "Canonical", "id": "fixture", "version": "1.0.0",
                "engines": {"nanobug": "*"},
                "commands": [{"id": "query", "title": "Canonical query", "module": "sql", "key": "F10"}],
                "translations": {
                    "en": {"commands": {"query": "Run query"}},
                    "zh-CN": {"commands": {"query": "执行查询"}}
                }
            },
            "digest": "fixture", "files": {}, "source": "fixture.zip"
        })).unwrap();
        let command = &release.manifest.commands[0];
        assert_eq!(release.command_title(command, "zh-CN"), "执行查询");
        assert_eq!(release.command_title(command, "de"), "Run query");
        assert_eq!(release.command_key(command), Some("F10"));
        release.keymaps.bindings.push(
            serde_json::from_value(json!({
                "keys": "<leader>sq", "command": "query", "title": "",
                "translations": {"en": "Query mapped", "zh-CN": " "}
            }))
            .unwrap(),
        );
        let command = &release.manifest.commands[0];
        assert_eq!(release.command_title(command, "zh-CN"), "Query mapped");
        assert_eq!(release.command_key(command), Some("<leader>sq"));
        assert_eq!(command.id, "query");
    }
}
