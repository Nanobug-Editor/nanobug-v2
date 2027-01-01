//! Full-context parsing with viewport-only captures for host-owned immutable spools.
use super::*;

/// At most two large trees/texts; cached keys include the private spool path and version.
#[derive(Default)]
pub(super) struct Viewports {
    entries: VecDeque<(std::path::PathBuf, Key, String, Tree)>,
    pub(super) dynamic: BTreeMap<String, Language>,
    pub(super) colors: highlight::GrammarHighlights,
}

impl Viewports {
    /// Parse the complete snapshot once; query only visible byte intervals on subsequent scrolls.
    pub(super) fn query(
        &mut self,
        parser: &mut Parser,
        path: std::path::PathBuf,
        language: String,
        opening: u64,
        revision: u64,
        ranges: Vec<ByteRange>,
    ) -> anyhow::Result<Value> {
        anyhow::ensure!(ranges.len() <= 512, "Too many syntax viewport ranges");
        let grammar = self
            .dynamic
            .get(&language)
            .cloned()
            .or_else(|| grammar(&language))
            .ok_or_else(|| anyhow::anyhow!("Grammar is not available"))?;
        let key = (language, opening, revision);
        let entry = if let Some(i) = self.entries.iter().position(|e| e.0 == path && e.1 == key) {
            self.entries.remove(i).unwrap()
        } else {
            let file = std::fs::File::open(&path)?;
            anyhow::ensure!(
                file.metadata()?.len() <= 64 * 1024 * 1024,
                "Syntax snapshot exceeds budget"
            );
            let mut text = String::new();
            std::io::Read::read_to_string(
                &mut std::io::Read::take(file, 64 * 1024 * 1024 + 1),
                &mut text,
            )?;
            anyhow::ensure!(
                text.len() <= 64 * 1024 * 1024,
                "Syntax snapshot exceeds budget"
            );
            // The worker is off the UI thread; cancellation of its receiver suppresses publication.
            let tree = parse_tree(
                parser,
                &grammar,
                text.as_bytes(),
                Instant::now() + Duration::from_secs(5),
            )?;
            while self.entries.len() >= 2
                || self.entries.iter().map(|e| e.2.len()).sum::<usize>() + text.len()
                    > 96 * 1024 * 1024
            {
                if self.entries.pop_front().is_none() {
                    break;
                }
            }
            (path, key, text, tree)
        };
        let mut captures = Vec::new();
        let deadline = Instant::now() + PARSE_BUDGET;
        let mut complete = true;
        for range in ranges {
            anyhow::ensure!(
                range.start <= range.end && range.end <= entry.2.len(),
                "Invalid syntax viewport"
            );
            complete &= self.colors.viewport(
                ParsedSource {
                    name: &entry.1.0,
                    grammar: &grammar,
                    root: entry.3.root_node(),
                    text: &entry.2,
                },
                range.start..range.end,
                &mut captures,
                deadline,
            );
        }
        captures.sort_by_key(|c| (c.range.start, c.range.end));
        captures.dedup_by(|a, b| a.range == b.range && a.name == b.name);
        self.entries.push_back(entry);
        Ok(
            json!({"opening":opening,"revision":revision,"captures":captures,"diagnostics":[],"complete":complete}),
        )
    }
}
