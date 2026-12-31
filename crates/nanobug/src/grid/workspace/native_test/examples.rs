//! Keep the published TOML as input to the same isolated host and installer as user files.

pub(in crate::grid::workspace) struct Shortcuts {
    pub fullscreen: String,
    pub settings: String,
    pub project: String,
    pub plain: String,
    pub command: String,
    pub invoke: String,
    pub word: String,
    pub limits: String,
    pub palette: String,
    pub prompt: String,
    pub typing: String,
    pub spelling: String,
}

pub(in crate::grid::workspace) fn shortcuts() -> Shortcuts {
    let [
        fullscreen,
        settings,
        project,
        plain,
        command,
        invoke,
        word,
        limits,
        palette,
        prompt,
        typing,
        spelling,
    ] = toml(include_str!(concat!(
        env!("NANOBUG_WORKSPACE_DIR"),
        "/docs/guide/shortcuts.md"
    )));
    Shortcuts {
        fullscreen,
        settings,
        project,
        plain,
        command,
        invoke,
        word,
        limits,
        palette,
        prompt,
        typing,
        spelling,
    }
}

pub(in crate::grid::workspace) fn hover() -> String {
    let [bindings] = toml(include_str!(concat!(
        env!("NANOBUG_WORKSPACE_DIR"),
        "/docs/guide/plugins.md"
    )));
    bindings
}

pub(in crate::grid::workspace) fn plugin_keymaps() -> [String; 3] {
    toml(include_str!(concat!(
        env!("NANOBUG_WORKSPACE_DIR"),
        "/docs/plugins/keymaps.md"
    )))
}

fn toml<const N: usize>(document: &str) -> [String; N] {
    let mut snippets = Vec::new();
    let mut lines = document.lines();
    while let Some(line) = lines.next() {
        let Some(fence @ ("```" | "~~~")) = line.trim().strip_suffix("toml") else {
            continue;
        };
        let mut snippet = String::new();
        for line in lines.by_ref() {
            if line.trim() == fence {
                snippets.push(snippet);
                break;
            }
            snippet.push_str(line);
            snippet.push('\n');
        }
    }
    snippets.try_into().unwrap_or_else(|found: Vec<_>| {
        panic!(
            "Expected {N} TOML examples; run the new examples through the host (found {})",
            found.len()
        )
    })
}
