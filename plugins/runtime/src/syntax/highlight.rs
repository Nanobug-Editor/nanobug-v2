//! Enrich presentation queries with the bundled grammar's captures and contextual token roles.

use super::policy;
use super::{
    ByteRange, Capture, Instant, Language, MAX_CAPTURES, ParsedSource, Query, descendants,
    query_captures,
};
use nanobug_bundled_languages::colors::{
    atomic as atomic_token, builtin_query, contextual, grammar_role, symbol_kind,
};
use nanobug_plugin_sdk::language::SyntaxKind::{self, *};
use nanobug_plugin_sdk::language::policy::Rules;
use std::collections::{BTreeMap, HashMap};

/// Reuse compiled built-in queries independently from untrusted plugin query strings.
#[derive(Default)]
pub(super) struct GrammarHighlights(HashMap<std::string::String, Query>);

impl GrammarHighlights {
    pub(super) fn install(
        &mut self,
        name: &str,
        grammar: &Language,
        source: &str,
    ) -> anyhow::Result<()> {
        self.0.insert(name.to_owned(), Query::new(grammar, source)?);
        Ok(())
    }
    /// Reuse grammar captures on the complete tree while returning only a bounded viewport.
    pub(super) fn viewport(
        &mut self,
        parsed: ParsedSource<'_>,
        range: std::ops::Range<usize>,
        captures: &mut Vec<Capture>,
        deadline: Instant,
    ) -> bool {
        let ParsedSource {
            name,
            grammar,
            root,
            text,
        } = parsed;
        if !self.0.contains_key(name)
            && let Ok(query) = Query::new(grammar, &builtin_query(name))
        {
            self.0.insert(name.into(), query);
        }
        let Some(query) = self.0.get(name) else {
            return false;
        };
        let (items, complete) = super::query_captures_in(
            query,
            root,
            text.as_bytes(),
            0,
            MAX_CAPTURES.saturating_sub(captures.len()),
            deadline,
            range.clone(),
        );
        for cap in items {
            if cap.range.start >= range.end || cap.range.end <= range.start {
                continue;
            }
            if let Some(kind) = text
                .get(cap.range.start..cap.range.end)
                .and_then(|s| grammar_role(policy::defaults(name), &cap.name, s))
            {
                captures.push(Capture {
                    name: kind.capture_group()[1..].into(),
                    range: cap.range,
                });
            }
        }
        complete
    }

    /// Replace lexical captures with finer roles, retaining folds and outline entries in document coordinates.
    pub(super) fn enrich(
        &mut self,
        parsed: ParsedSource<'_>,
        rules: &Rules,
        captures: &mut Vec<Capture>,
        deadline: Instant,
    ) -> bool {
        let ParsedSource {
            name,
            grammar,
            root,
            text,
        } = parsed;
        let mut roles = BTreeMap::<(usize, usize), (u8, SyntaxKind)>::new();
        let mut insert = |start, end, rank, kind| {
            if start < end {
                let slot = roles.entry((start, end)).or_insert((rank, kind));
                if rank >= slot.0 {
                    *slot = (rank, kind);
                }
            }
        };
        captures.retain(|cap| {
            let range = cap.range;
            if let Some(kind) =
                SyntaxKind::from_capture(&cap.name).or_else(|| SyntaxKind::extension(&cap.name))
            {
                // Legacy categories invite refinement. A provider's specific role is authoritative.
                let rank = match kind {
                    Keyword | Type | Function | String | Constant | Comment | Attribute => 2,
                    _ => 10,
                };
                insert(range.start, range.end, rank, kind);
                false
            } else {
                if let Some(kind) = cap.name.strip_prefix("symbol.").and_then(symbol_kind) {
                    insert(range.start, range.end, 6, kind);
                }
                true
            }
        });
        if !self.0.contains_key(name) {
            let source = builtin_query(name);
            if let Ok(query) = Query::new(grammar, &source) {
                self.0.insert(name.into(), query);
            }
        }
        let mut complete = true;
        if let Some(query) = self.0.get(name) {
            let (standard, all) =
                query_captures(query, root, text.as_bytes(), 0, MAX_CAPTURES, deadline);
            complete &= all;
            for cap in standard {
                let r = cap.range;
                let Some(fragment) = text.get(r.start..r.end) else {
                    continue;
                };
                if let Some(kind) = grammar_role(rules, &cap.name, fragment) {
                    let rank = match kind {
                        Variable => 0,
                        String | Type | Constant | Keyword | Function | Comment | Attribute => 1,
                        _ => 4,
                    };
                    insert(r.start, r.end, rank, kind);
                }
            }
        }
        let mut atomic = Vec::<std::ops::Range<usize>>::new();
        for node in descendants(root) {
            if Instant::now() >= deadline {
                complete = false;
                break;
            }
            let range = node.byte_range();
            let Some(value) = text.get(range.clone()) else {
                continue;
            };
            if atomic_token(node) && atomic.last().is_none_or(|r| range.start >= r.end) {
                atomic.push(range.clone());
            }
            if let Some((rank, kind)) = contextual(rules, node, value) {
                insert(range.start, range.end, rank, kind);
            }
            if matches!(
                node.kind(),
                "comment"
                    | "line_comment"
                    | "block_comment"
                    | "documentation_comment"
                    | "doc_comment"
            ) {
                for (offset, _) in value.match_indices(['T', 'F']) {
                    let marker = ["TODO", "FIXME"]
                        .into_iter()
                        .find(|m| value[offset..].starts_with(m));
                    if let Some(marker) = marker {
                        let end = offset + marker.len();
                        let part = |c: char| c.is_alphanumeric() || c == '_';
                        if !value[..offset].ends_with(part) && !value[end..].starts_with(part) {
                            insert(range.start + offset, range.start + end, 9, TodoComment);
                        }
                    }
                }
            }
        }
        // Some providers also capture children of an indivisible token.
        // The complete lexical token is the user-facing unit in these cases.
        roles.retain(|&(start, end), _| {
            let i = atomic.partition_point(|r| r.end <= start);
            !atomic.get(i).is_some_and(|r| {
                r.start <= start && end <= r.end && (r.start, r.end) != (start, end)
            })
        });
        let room = MAX_CAPTURES.saturating_sub(captures.len());
        complete &= roles.len() <= room;
        captures.extend(
            roles
                .into_iter()
                .take(room)
                .map(|((start, end), (_, kind))| Capture {
                    name: kind.capture_group()[1..].into(),
                    range: ByteRange { start, end },
                }),
        );
        captures.sort_by_key(|c| c.range.start);
        complete
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each bundled query must compile against its actual grammar before it can color documents.
    #[test]
    fn builtin_highlight_queries_match_their_grammars() {
        for name in [
            "rust",
            "javascript",
            "jsx",
            "typescript",
            "tsx",
            "c",
            "cpp",
            "css",
            "html",
            "vue",
            "go",
            "java",
            "csharp",
            "lua",
            "php",
            "python",
            "ruby",
            "sql",
            "json",
            "toml",
            "yaml",
            "svelte",
        ] {
            let lang = super::super::grammar(name).unwrap();
            Query::new(&lang, &builtin_query(name)).unwrap_or_else(|e| panic!("{name}: {e}"));
        }
    }
}
