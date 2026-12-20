//! Map literal project exclusions onto plugin-specified settings paths.
use super::Server;
use anyhow::{Result, ensure};
use serde_json::{Map, Value, json};
use std::{path::Path, process::Command};

pub(super) fn apply(
    server: Server,
    root: &Path,
    exclusions: &[String],
    command: &mut Command,
    options: &mut Value,
    configuration: &mut Map<String, Value>,
) -> Result<()> {
    if exclusions.is_empty() {
        return Ok(());
    }
    let mut settings = Value::Object(std::mem::take(configuration));
    for map in &server.client().exclusions {
        if map
            .unless_arg
            .as_ref()
            .is_some_and(|v| command.get_args().any(|arg| arg == v.as_str()))
        {
            continue;
        }
        let mut paths = map.defaults.clone();
        let mut bytes = 0;
        for directory in exclusions {
            if map.skip_wildcards && directory.contains(['*', '?', '\\']) {
                continue;
            }
            let mut dir = if map.absolute {
                portable_path(&root.join(directory))
            } else {
                directory.clone()
            };
            if map.literal_globs {
                dir = escape_glob(&dir);
            }
            for pattern in &map.patterns {
                let value = pattern.replace("{}", &dir);
                bytes += value.len();
                ensure!(
                    bytes <= 1024 * 1024 && paths.len() < 16384,
                    "Exclusion mapping too large"
                );
                paths.push(value)
            }
        }
        if paths.len() == map.defaults.len() {
            continue;
        }
        for (keys, value) in [
            (&map.initialization, &mut *options),
            (&map.configuration, &mut settings),
        ] {
            for key in keys {
                let mut at = &mut *value;
                for part in key.split('.') {
                    ensure!(at.is_null() || at.is_object(), "Invalid server option path");
                    at = &mut at[part];
                }
                *at = json!(paths);
            }
        }
    }
    if let Value::Object(map) = settings {
        *configuration = map
    }
    Ok(())
}
fn portable_path(path: &Path) -> String {
    let path = path.to_string_lossy();
    if cfg!(windows) {
        let path = path.replace('\\', "/");
        if let Some(share) = path.strip_prefix("//?/UNC/") {
            format!("//{share}")
        } else {
            path.strip_prefix("//?/").unwrap_or(&path).to_owned()
        }
    } else {
        path.into_owned()
    }
}

/// Escape glob metacharacters so a literal project directory `path` stays literal.
fn escape_glob(path: &str) -> String {
    let mut pattern = String::new();
    for ch in path.chars() {
        if matches!(
            ch,
            '\\' | '?' | '*' | '[' | ']' | '{' | '}' | '(' | ')' | '!' | '+' | '@'
        ) {
            pattern.push('\\');
        }
        pattern.push(ch);
    }
    pattern
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Both contributions reach the settings endpoint each backend reads.
    #[test]
    fn backend_scan_exclusions_configure_both_paths() -> Result<()> {
        let root = if cfg!(windows) {
            Path::new(r"\\?\C:\project")
        } else {
            Path::new("/project")
        };
        let excludes = ["auto-artifacts".to_owned(), "manual-artifacts".to_owned()];
        let mut command = Command::new("fixture");
        let mut options = Value::Null;
        let mut settings = Map::new();

        apply(
            Server::Go,
            root,
            &excludes,
            &mut command,
            &mut options,
            &mut settings,
        )?;
        assert_eq!(
            options["directoryFilters"],
            json!(["-**/node_modules", "-auto-artifacts", "-manual-artifacts"])
        );
        assert_eq!(settings["gopls"], options);

        apply(
            Server::Python,
            root,
            &excludes,
            &mut command,
            &mut options,
            &mut settings,
        )?;
        assert_eq!(
            settings["python"]["analysis"]["exclude"][3],
            "auto-artifacts"
        );
        assert_eq!(
            settings["python"]["analysis"]["exclude"][4],
            "manual-artifacts"
        );

        apply(
            Server::Java,
            root,
            &excludes,
            &mut command,
            &mut options,
            &mut settings,
        )?;
        let java = &options["settings"]["java"]["import"]["exclusions"];
        let prefix = if cfg!(windows) {
            "C:/project"
        } else {
            "/project"
        };
        assert_eq!(java[4], format!("{prefix}/auto-artifacts/**"));
        assert_eq!(java[7], format!("{prefix}/manual-artifacts"));

        apply(
            Server::Php,
            root,
            &excludes,
            &mut command,
            &mut options,
            &mut settings,
        )?;
        let php = &settings["intelephense"]["files"]["exclude"];
        assert_eq!(php[10], "auto-artifacts/**");
        assert_eq!(php[11], "manual-artifacts/**");

        let mut command = Command::new("phpactor");
        command.arg("language-server");
        settings.clear();
        apply(
            Server::Php,
            root,
            &excludes,
            &mut command,
            &mut options,
            &mut settings,
        )?;
        assert_eq!(command.get_args().count(), 1);
        assert!(settings.is_empty());
        Ok(())
    }
}

#[cfg(test)]
mod front_tests {
    use super::*;

    /// Keep existing server preferences and apply both merged directory exclusions.
    #[test]
    fn frontend_preferences_exclude_only_workspace_relative_auto_imports() -> Result<()> {
        let exclusions = vec!["automatic/cache".into(), "manual [cache]".into()];
        let expected = json!(["./automatic/cache/**", "./manual [cache]/**"]);
        let root = Path::new(".");
        let mut command = Command::new("server");
        let mut options = json!({"preferences": {"quotePreference": "single"}, "plugins": ["vue"]});
        let mut configuration = Map::new();

        apply(
            Server::Typescript,
            root,
            &exclusions,
            &mut command,
            &mut options,
            &mut configuration,
        )?;
        assert_eq!(
            options["preferences"]["autoImportFileExcludePatterns"],
            expected
        );
        assert_eq!(options["preferences"]["quotePreference"], "single");
        assert_eq!(options["plugins"], json!(["vue"]));
        assert!(configuration.is_empty());

        apply(
            Server::Astro,
            root,
            &exclusions,
            &mut command,
            &mut options,
            &mut configuration,
        )?;
        assert_eq!(
            configuration["typescript"]["preferences"]["autoImportFileExcludePatterns"],
            expected
        );
        assert!(options.get("configuration").is_none());

        apply(
            Server::Svelte,
            root,
            &exclusions,
            &mut command,
            &mut options,
            &mut configuration,
        )?;
        assert_eq!(
            options["configuration"]["javascript"]["preferences"]["autoImportFileExcludePatterns"],
            expected
        );
        let mut options = Value::Null;
        apply(
            Server::Typescript,
            root,
            &["literal?".into()],
            &mut command,
            &mut options,
            &mut configuration,
        )?;
        assert!(options.is_null());
        Ok(())
    }
}
