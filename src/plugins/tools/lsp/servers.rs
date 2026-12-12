//! The same validated declaration drives every standard input/output language module.
use crate::plugins::profiles::PREVIOUS;
use anyhow::{Result, ensure};
use nanobug_plugin_sdk::profiles::{ClientOptions, CommandSpec, LanguageServer};
use serde::{Deserialize, Serialize};
use std::{path::Path, process::Command};

#[cfg(windows)]
mod windows;

#[derive(Clone, Debug, Serialize, Eq, PartialEq)]
#[serde(untagged)]
pub enum Server {
    Named(&'static str),
    Plugin(Box<LanguageServer>),
}

impl<'de> Deserialize<'de> for Server {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Wire {
            Alias(String),
            Declaration(Box<LanguageServer>),
        }
        match Wire::deserialize(deserializer)? {
            Wire::Declaration(spec) => Ok(Self::Plugin(spec)),
            Wire::Alias(alias) => PREVIOUS
                .servers
                .get_key_value(&alias)
                .map(|(name, _)| Self::Named(name))
                .ok_or_else(|| serde::de::Error::custom("unknown language server")),
        }
    }
}

pub(in crate::plugins) fn valid_command(command: &CommandSpec) -> bool {
    let valid = crate::plugins::package::valid_id;
    valid(&command.executable)
        && command.args.iter().all(|a| !a.contains('\0'))
        && command.cache.as_deref().is_none_or(valid)
        && command.homes.iter().all(|k| valid_variable(k))
        && command.distribution.as_deref().is_none_or(|path| {
            !path.is_empty() && Path::new(path).file_name().is_some_and(|n| n == path)
        })
}

pub(in crate::plugins) fn valid_variable(key: &str) -> bool {
    !key.is_empty()
        && key
            .bytes()
            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == b'_')
}

impl Server {
    pub(in crate::plugins) fn original() -> Self {
        Self::Named(&PREVIOUS.legacy_server)
    }
    pub(super) fn spec(&self) -> &LanguageServer {
        match self {
            Self::Named(name) => &PREVIOUS.servers[*name],
            Self::Plugin(s) => s,
        }
    }
    pub(in crate::plugins) fn client(&self) -> &ClientOptions {
        &self.spec().client
    }
    pub(super) fn previous_adapter(&self) -> Option<String> {
        if let Self::Named(name) = self {
            PREVIOUS.adapters.get(*name).cloned()
        } else {
            None
        }
    }
    pub(in crate::plugins) fn needs_adapter(&self) -> bool {
        matches!(self, Self::Plugin(_))
            && (!self.client().hooks.is_empty() || self.client().companion.is_some())
    }
    pub(in crate::plugins) fn validate(
        &self,
        extensions: &std::collections::BTreeSet<String>,
    ) -> Result<()> {
        let spec = self.spec();
        let valid = crate::plugins::package::valid_id;
        let c = &spec.client;
        ensure!(
            valid(&spec.executable)
                && valid(&spec.language)
                && !spec.extensions.is_empty()
                && (matches!(self, Self::Named(_)) || spec.extensions.is_subset(extensions))
                && spec.snapshot_extension.as_deref().is_none_or(valid)
                && spec.settings_id.as_deref().is_none_or(valid)
                && spec
                    .environment
                    .iter()
                    .all(|(key, value)| valid_variable(key) && !value.contains('\0'))
                && spec.args.iter().all(|s| !s.contains('\0'))
                && c.alternatives.iter().all(valid_command)
                && c.languages.iter().all(|(ext, lang)| valid(ext)
                    && valid(lang)
                    && (spec.extensions.contains(ext) || c.overlays.contains(ext)))
                && c.aliases.iter().all(|(from, to)| valid(from) && valid(to))
                && c.overlays.iter().all(|ext| c.languages.contains_key(ext))
                && c.declaration_field
                    .as_ref()
                    .is_none_or(|name| name.len() <= 64 && !name.contains(char::is_control))
                && c.ready_pointer
                    .as_ref()
                    .is_none_or(|p| p.starts_with('/') && p.len() <= 256)
                && c.windows.as_ref().is_none_or(|w| w
                    .variables
                    .iter()
                    .chain(w.directories.keys())
                    .all(|key| valid_variable(key)))
                && c.companion.as_ref().is_none_or(|s| valid(&s.executable)
                    && !s.entry.is_empty()
                    && s.package_levels.unwrap_or(0) <= 8
                    && s.args.iter().all(|s| !s.contains('\0')))
                && c.exclusions.iter().all(|x| x
                    .initialization
                    .iter()
                    .chain(&x.configuration)
                    .all(|k| k.len() <= 256
                        && k.split('.').count() <= 12
                        && k.split('.').all(|v| !v.is_empty()))),
            "Invalid language server declaration"
        );
        Ok(())
    }
    pub(crate) fn name(&self) -> &str {
        self.client()
            .label
            .as_deref()
            .unwrap_or(&self.spec().executable)
    }
    pub(in crate::plugins) fn active_only(&self) -> bool {
        self.spec().active_only
    }
    pub(in crate::plugins) fn guest_completion(&self) -> bool {
        self.spec().guest_completion
    }
    pub(super) fn snapshot_extension(&self) -> Option<&str> {
        self.spec().snapshot_extension.as_deref()
    }
    pub(super) fn scalar_positions(&self) -> bool {
        self.spec().scalar_positions
    }
    pub(super) fn settings_id(&self) -> Option<&str> {
        self.spec().settings_id.as_deref()
    }
    pub(super) fn command(&self, root: &Path) -> Result<Command> {
        #[cfg(windows)]
        if let Some(settings) = self.client().windows.as_ref() {
            return windows::command(root, self.spec(), settings);
        }
        super::adapter::command(root, self.spec())
    }
    pub(in crate::plugins) fn language_id(&self, file: &Path) -> Option<&str> {
        let ext = file.extension()?.to_str()?.to_ascii_lowercase();
        self.client()
            .languages
            .get(&ext)
            .map(String::as_str)
            .or_else(|| {
                self.spec()
                    .extensions
                    .contains(&ext)
                    .then_some(&self.spec().language)
            })
    }
    pub(in crate::plugins) fn explicit_language_id(&self, id: &str) -> Option<&str> {
        self.client()
            .aliases
            .get(id)
            .map(String::as_str)
            .or_else(|| {
                std::iter::once(&self.spec().language)
                    .chain(self.client().languages.values())
                    .find(|v| v.as_str() == id)
                    .map(String::as_str)
            })
    }
    pub(in crate::plugins) fn accepts_project_overlay(&self, path: &Path) -> bool {
        path.extension()
            .and_then(|s| s.to_str())
            .is_some_and(|ext| self.client().overlays.contains(&ext.to_ascii_lowercase()))
    }
}

// Old release fixtures exercise the same catalog as previously installed ZIPs.
#[cfg(test)]
#[allow(non_upper_case_globals)]
impl Server {
    pub(in crate::plugins) const RustAnalyzer: Self = Self::Named("rust-analyzer");
    pub(in crate::plugins) const Typescript: Self = Self::Named("typescript");
    pub(in crate::plugins) const Html: Self = Self::Named("html");
    pub(in crate::plugins) const Css: Self = Self::Named("css");
    pub(in crate::plugins) const Python: Self = Self::Named("python");
    pub(in crate::plugins) const Go: Self = Self::Named("go");
    pub(in crate::plugins) const Csharp: Self = Self::Named("csharp");
    pub(in crate::plugins) const Java: Self = Self::Named("java");
    pub(in crate::plugins) const Php: Self = Self::Named("php");
    pub(in crate::plugins) const Kotlin: Self = Self::Named("kotlin");
    pub(in crate::plugins) const Ruby: Self = Self::Named("ruby");
    pub(in crate::plugins) const Angular: Self = Self::Named("angular");
    pub(in crate::plugins) const Vue: Self = Self::Named("vue");
    pub(in crate::plugins) const Svelte: Self = Self::Named("svelte");
    pub(in crate::plugins) const Astro: Self = Self::Named("astro");
    fn options(&self, root: &Path, exclusions: &[String]) -> serde_json::Value {
        let mut options = self.client().initialization.clone();
        super::settings::apply(
            self.clone(),
            root,
            exclusions,
            &mut Command::new("example"),
            &mut options,
            &mut Default::default(),
        )
        .unwrap();
        options
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugins::tools::lsp::{ProjectSettings, ScanExclusions};
    use serde_json::{Value, json};
    use std::{fs, sync::Arc};

    /// Apply JS defaults and project TOML together, with the new path taking precedence over JSON.
    #[test]
    fn rust_scan_exclusions_merge_by_plugin_id() -> Result<()> {
        let project = tempfile::tempdir()?;
        let root = project.path();
        let rust_options = |settings: &ProjectSettings| -> Result<Value> {
            let exclusions = ScanExclusions::load(root, Some(settings), None)?;
            Ok(Server::RustAnalyzer.options(root, exclusions.directories()))
        };
        let mut settings = ProjectSettings {
            plugin_id: "rust".into(),
            automatic_exclusions: Arc::from([]),
        };
        fs::write(root.join(".gitignore"), "/test-output/\n")?;
        assert!(rust_options(&settings)?.get("files").is_none());

        fs::create_dir(root.join(".nb"))?;
        fs::write(
            root.join(".nb/rust-analyzer.json"),
            r#"{"excludeDirs":["legacy"]}"#,
        )?;
        settings.automatic_exclusions = Arc::from(["fuzz/artifacts".to_owned()]);
        assert_eq!(
            rust_options(&settings)?["files"]["excludeDirs"],
            json!(["fuzz/artifacts", "legacy"])
        );

        let directory = root.join(".nb/plugin-setting");
        fs::create_dir(&directory)?;
        let config = directory.join("rust.toml");
        fs::write(
            &config,
            r#"excludeDirs = ["fuzz/artifacts/", "test-output", "build/报告"]"#,
        )?;
        let options = rust_options(&settings)?;
        assert_eq!(
            options["files"]["excludeDirs"],
            json!(["fuzz/artifacts", "test-output", "build/报告"])
        );
        assert_eq!(options["diagnostics"]["enable"], true);
        assert_eq!(Server::Html.options(root, &[]), Value::Null);

        settings.plugin_id = "custom-rust".into();
        assert_eq!(
            rust_options(&settings)?["files"]["excludeDirs"],
            json!(["fuzz/artifacts"])
        );
        fs::write(
            directory.join("custom-rust.toml"),
            r#"excludeDirs = ["../another-project"]"#,
        )?;
        let error = rust_options(&settings).unwrap_err();
        assert!(error.to_string().contains("relative to the workspace"));
        Ok(())
    }
}
