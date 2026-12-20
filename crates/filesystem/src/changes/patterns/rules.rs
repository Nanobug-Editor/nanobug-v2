//! Project-relative filters for bulk repair only; explicit file and metadata subscriptions bypass them.

use crate::display_path;
use serde::Deserialize;
use std::{io::Read, path::Path, sync::Arc};

/// Settings are deliberately separate from explorer visibility and Git's ignore rules.
pub(super) const CONFIG_PATH: &str = ".nb/file-watch.toml";
const DEFAULT_DIRECTORIES: &[&str] = &[
    ".git",
    ".hg",
    ".svn",
    "target",
    "node_modules",
    "__pycache__",
    ".venv",
];

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
struct Settings {
    /// Apply the built-in directory names at any depth below the project root.
    use_default_excludes: bool,
    /// Project-relative globs; matching directories exclude their entire subtree.
    exclude: Vec<String>,
    /// Explicit exceptions win over defaults, custom exclusions, and consumer exclusions.
    include: Vec<String>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            use_default_excludes: true,
            exclude: Vec::new(),
            include: Vec::new(),
        }
    }
}

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Config {
    #[serde(rename = "fileWatch")]
    file_watch: Settings,
}

struct Rule {
    matcher: globset::GlobMatcher,
    /// `directory/**` also excludes the directory itself, before opening its listing.
    subtree: Option<globset::GlobMatcher>,
    /// Literal prefix used to retain just the ancestor route to an include exception.
    prefix: String,
}

/// Compiled once per project configuration revision, shared by all its pattern consumers.
pub(super) struct Rules {
    settings: Settings,
    exclude: Vec<Rule>,
    include: Vec<Rule>,
}

/// Keep the last valid rules when a partial save or invalid configuration is observed.
pub(super) struct ProjectRules {
    pub rules: Arc<Rules>,
    pub checked: bool,
    error: Option<String>,
}

impl Default for ProjectRules {
    fn default() -> Self {
        Self {
            rules: Arc::new(Rules::compile(Settings::default()).expect("empty default rules")),
            checked: false,
            error: None,
        }
    }
}

impl ProjectRules {
    /// Return whether the policy changed and at most one notice per distinct invalid configuration.
    pub fn refresh(&mut self, root: &Path) -> (bool, Option<String>) {
        self.checked = true;
        match Rules::load(root) {
            Ok(rules) => {
                self.error = None;
                if self.rules.settings == rules.settings {
                    (false, None)
                } else {
                    self.rules = Arc::new(rules);
                    (true, None)
                }
            }
            Err(error) => {
                let notice = (self.error.as_ref() != Some(&error)).then(|| error.clone());
                self.error = Some(error);
                (false, notice)
            }
        }
    }
}

impl Rules {
    /// Read a small project configuration on the background repair lane, never the UI thread.
    fn load(root: &Path) -> Result<Self, String> {
        let path = root.join(CONFIG_PATH);
        let read = || -> Result<Self, String> {
            let file = match std::fs::File::open(&path) {
                Ok(file) => file,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                    return Self::compile(Settings::default());
                }
                Err(error) => return Err(error.to_string()),
            };
            if super::super::identity::FileIdentity::at(&path).is_none() {
                return Err("linked or inaccessible watch configuration".into());
            }
            let mut text = String::new();
            file.take(65_537)
                .read_to_string(&mut text)
                .map_err(|error| error.to_string())?;
            if text.len() > 65_536 {
                return Err("file watch configuration exceeds 64 KiB".into());
            }
            let config: Config = toml::from_str(&text).map_err(|error| error.to_string())?;
            Self::compile(config.file_watch)
        };
        read().map_err(|error| {
            format!(
                "{}: {error}; keeping the last valid file watch rules",
                display_path(&path)
            )
        })
    }

    fn compile(settings: Settings) -> Result<Self, String> {
        if settings.exclude.len() + settings.include.len() > 256 {
            return Err("file watch configuration allows at most 256 rules".into());
        }
        let compile = |items: &[String]| {
            items
                .iter()
                .map(|item| Rule::new(item))
                .collect::<Result<Vec<_>, _>>()
        };
        Ok(Self {
            exclude: compile(&settings.exclude)?,
            include: compile(&settings.include)?,
            settings,
        })
    }

    /// Decide before reading file contents. Consumer directories are project-relative literal paths.
    pub fn allows(&self, relative: &Path, directory: bool, consumer_dirs: &[String]) -> bool {
        let path = portable_path(relative);
        if self
            .include
            .iter()
            .any(|rule| rule.matches(&path, directory))
        {
            return true;
        }
        let parent = if directory {
            path.as_str()
        } else {
            path.rsplit_once('/').map_or("", |(parent, _)| parent)
        };
        !(self.settings.use_default_excludes
            && parent.split('/').any(|component| {
                DEFAULT_DIRECTORIES
                    .iter()
                    .any(|name| same_component(component, name))
            })
            || consumer_dirs
                .iter()
                .any(|dir| at_or_below(&path, &fold_case(&dir.replace('\\', "/"))))
            || self
                .exclude
                .iter()
                .any(|rule| rule.matches(&path, directory)))
    }

    /// A pruned directory is visited only when an include might match below it.
    pub fn descends(&self, relative: &Path, consumer_dirs: &[String]) -> bool {
        self.allows(relative, true, consumer_dirs)
            || self.include.iter().any(|rule| {
                let path = portable_path(relative);
                at_or_below(&rule.prefix, &path) || at_or_below(&path, &rule.prefix)
            })
    }
}

impl Rule {
    fn new(pattern: &str) -> Result<Self, String> {
        let mut pattern = pattern.replace('\\', "/");
        if pattern.is_empty()
            || pattern.len() > 4096
            || pattern.starts_with('/')
            || pattern.contains(':')
            || pattern.split('/').any(|part| part == ".." || part == ".")
        {
            return Err(format!(
                "invalid project-relative file watch rule: {pattern:?}"
            ));
        }
        if pattern.ends_with('/') {
            pattern.push_str("**");
        }
        let compile = |glob: &str| {
            globset::GlobBuilder::new(glob)
                .literal_separator(true)
                .backslash_escape(false)
                .case_insensitive(cfg!(windows))
                .build()
                .map(|glob| glob.compile_matcher())
                .map_err(|error| format!("invalid file watch rule {pattern:?}: {error}"))
        };
        let prefix = pattern
            .split('/')
            .take_while(|part| !part.contains(['*', '?', '[', '{']))
            .collect::<Vec<_>>()
            .join("/");
        Ok(Self {
            matcher: compile(&pattern)?,
            subtree: pattern.strip_suffix("/**").map(compile).transpose()?,
            prefix: fold_case(&prefix),
        })
    }

    /// Directory matches apply to descendants; file patterns match only the relevant path.
    fn matches(&self, path: &str, directory: bool) -> bool {
        let mut ancestor = path;
        let mut directory = directory;
        loop {
            if self.matcher.is_match(ancestor)
                || directory
                    && self
                        .subtree
                        .as_ref()
                        .is_some_and(|matcher| matcher.is_match(ancestor))
            {
                return true;
            }
            let Some((parent, _)) = ancestor.rsplit_once('/') else {
                return false;
            };
            ancestor = parent;
            directory = true;
        }
    }
}

fn portable_path(path: &Path) -> String {
    fold_case(&path.to_string_lossy().replace('\\', "/"))
}

fn fold_case(path: &str) -> String {
    if cfg!(windows) {
        path.to_lowercase()
    } else {
        path.to_owned()
    }
}

fn same_component(left: &str, right: &str) -> bool {
    if cfg!(windows) {
        left.eq_ignore_ascii_case(right)
    } else {
        left == right
    }
}

/// Component boundaries keep `target-extra` distinct from `target`.
fn at_or_below(path: &str, ancestor: &str) -> bool {
    ancestor.is_empty()
        || path == ancestor
        || path
            .strip_prefix(ancestor)
            .is_some_and(|suffix| suffix.starts_with('/'))
}
