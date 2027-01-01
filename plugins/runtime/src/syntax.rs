//! Shared, bounded Tree-sitter parsing in its own worker role.

mod highlight;
mod policy;
use nanobug_plugin_sdk::language::policy::Rules;
mod viewport;
use crate::Output;
use nanobug_bundled_languages::embedded_region;
pub(super) use nanobug_bundled_languages::grammar;
use nanobug_plugin_sdk::language::HIGHLIGHT_QUERY_PREFIX;
use nanobug_plugin_sdk::{
    Diagnostic, DiagnosticSeverity, DocumentSnapshot,
    language::{ByteRange, Capture, SyntaxQuery},
};
use nanobug_plugin_wire::{ErrorKind, Reply, Request, receive};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, VecDeque},
    io::BufRead,
    ops::{ControlFlow, Range},
    time::{Duration, Instant},
};
use tree_sitter::{
    Language, Node, Parser, Query, QueryCursor, QueryCursorOptions, StreamingIterator, Tree,
};

const MAX_NODES: usize = 2048;
/// Keep complete native node lists under the bounded reply size.
const MAX_SELECTION_NODES: usize = 24_000;
/// Cap both capture traffic and syntax error rows for a single snapshot.
const MAX_CAPTURES: usize = nanobug_plugin_sdk::syntax::MAX_HIGHLIGHTS;
const MAX_DIAGNOSTICS: usize = 80;
const MAX_EMBEDDED_RANGES: usize = 32;
const MAX_CACHED: usize = 12;
const PARSE_BUDGET: Duration = Duration::from_millis(500);
type Key = (String, u64, u64);

/// A grammar and its parsed text. All node offsets refer to this exact source slice.
#[derive(Clone, Copy)]
struct ParsedSource<'a> {
    name: &'a str,
    grammar: &'a Language,
    root: Node<'a>,
    text: &'a str,
}

/// A view of the same versioned Tree-sitter tree.
enum Projection<'a> {
    /// Legacy node details for plugins.
    Outline,
    /// Named captures and error diagnostics for a plugin query.
    Query(&'a str),
    /// Named UTF-8 byte intervals for native selection.
    Selection,
}

/// Reuse parse results for the same document version and grammar.
pub(super) fn serve(mut input: impl BufRead, output: Output) -> anyhow::Result<()> {
    let mut syntax = Syntax::default();
    let mut viewports = viewport::Viewports::default();
    while let Some(request) = receive(&mut input)? {
        let (id, result) = match request {
            Request::LoadGrammar {
                id,
                language,
                symbol,
                bytes,
                highlights,
            } => (
                id,
                syntax.install(&mut viewports, language, &symbol, &bytes, &highlights),
            ),
            Request::Parse {
                id,
                language,
                document,
            } => (id, syntax.run(language, &document, Projection::Outline)),
            Request::QuerySyntax {
                id,
                language,
                query,
                document,
            } => (
                id,
                syntax.run(language, &document, Projection::Query(&query)),
            ),
            Request::SyntaxNodes {
                id,
                language,
                document,
            } => (id, syntax.run(language, &document, Projection::Selection)),
            Request::SyntaxViewport {
                id,
                language,
                path,
                opening,
                revision,
                ranges,
            } => (
                id,
                viewports.query(
                    &mut syntax.parser,
                    path,
                    language,
                    opening,
                    revision,
                    ranges,
                ),
            ),
            _ => anyhow::bail!("unexpected syntax request"),
        };
        match result {
            Ok(value) => output.send(Reply::Parsed { id, value })?,
            Err(error) => output.error(id, ErrorKind::Invalid, error)?,
        }
    }
    Ok(())
}

/// Keep trees independently of the requested projection so plugins share the same parse.
#[derive(Default)]
struct Syntax {
    dynamic: BTreeMap<String, Language>,
    parser: Parser,
    trees: VecDeque<(Key, Tree, Option<Value>)>,
    queries: VecDeque<(String, String, Query, policy::Policy)>,
    highlights: highlight::GrammarHighlights,
    embedded_queries: BTreeMap<(String, String), Query>,
}

mod install;

impl Syntax {
    /// Parse or reuse the tree for `doc` in `language` and produce its requested `projection`.
    fn run(
        &mut self,
        language: String,
        doc: &DocumentSnapshot,
        projection: Projection<'_>,
    ) -> anyhow::Result<Value> {
        anyhow::ensure!(
            doc.text.len() <= nanobug_plugin_sdk::syntax::MAX_TEXT_BYTES,
            "Document exceeds syntax worker limit"
        );
        let base = self
            .dynamic
            .get(&language)
            .cloned()
            .or_else(|| grammar(&language))
            .ok_or_else(|| anyhow::anyhow!("Grammar is not available"))?;
        let deadline = Instant::now() + PARSE_BUDGET;
        let key = (language, doc.opening, doc.revision);
        let mut entry = if let Some(index) = self.trees.iter().position(|entry| entry.0 == key) {
            self.trees.remove(index).expect("cached syntax tree")
        } else {
            let tree = parse_tree(&mut self.parser, &base, doc.text.as_bytes(), deadline)?;
            if self.trees.len() == MAX_CACHED {
                self.trees.pop_front();
            }
            (key, tree, None)
        };
        let result = match projection {
            Projection::Query(source) => self.query(
                &entry.0.0,
                &base,
                source,
                entry.1.root_node(),
                doc,
                deadline,
            ),
            Projection::Selection => selection_nodes(
                &mut self.parser,
                &entry.0.0,
                &doc.text,
                entry.1.root_node(),
                deadline,
            )
            .and_then(|nodes| Ok(serde_json::to_value(nodes)?)),
            Projection::Outline => {
                if let Some(value) = &entry.2 {
                    let mut value = value.clone();
                    value["cached"] = Value::Bool(true);
                    Ok(value)
                } else {
                    project_nodes(
                        &mut self.parser,
                        &entry.0.0,
                        doc,
                        entry.1.root_node(),
                        deadline,
                    )
                    .inspect(|value| entry.2 = Some(value.clone()))
                }
            }
        };
        self.trees.push_back(entry);
        result
    }

    /// Compile and reuse a small grammar query, then return captures and parser errors for `doc`.
    fn query(
        &mut self,
        language: &str,
        grammar: &Language,
        source: &str,
        root: Node<'_>,
        doc: &DocumentSnapshot,
        deadline: Instant,
    ) -> anyhow::Result<Value> {
        anyhow::ensure!(source.len() <= 8 * 1024, "Syntax query exceeds size limit");
        let entry = if let Some(index) = self
            .queries
            .iter()
            .position(|entry| entry.0 == language && entry.1 == source)
        {
            self.queries.remove(index).expect("cached syntax query")
        } else {
            let query = Query::new(grammar, source)?;
            if self.queries.len() == MAX_CACHED {
                self.queries.pop_front();
            }
            (
                language.into(),
                source.into(),
                query,
                policy::Policy::read(source)?,
            )
        };
        let result = (|| {
            let mut result = capture(&entry.2, root, doc, deadline)?;
            let parsed = ParsedSource {
                name: language,
                grammar,
                root,
                text: &doc.text,
            };
            let rich = source.starts_with(HIGHLIGHT_QUERY_PREFIX);
            if rich {
                result.complete &= self.highlights.enrich(
                    parsed,
                    entry.3.rules(language),
                    &mut result.captures,
                    deadline,
                );
            }
            if (0..entry.2.pattern_count()).any(|index| {
                entry
                    .2
                    .property_settings(index)
                    .iter()
                    .any(|setting| setting.key.as_ref() == "nanobug.embedded")
            }) {
                self.append_embedded(parsed, &entry.3, &mut result, deadline, rich);
            }
            Ok(serde_json::to_value(result)?)
        })();
        self.queries.push_back(entry);
        result
    }

    /// Project embedded captures back into the enclosing document.
    fn append_embedded(
        &mut self,
        parsed: ParsedSource<'_>,
        policy: &policy::Policy,
        result: &mut SyntaxQuery,
        deadline: Instant,
        rich: bool,
    ) {
        let ParsedSource {
            name, root, text, ..
        } = parsed;
        let rules = policy.rules(name);
        if rules.regions.is_empty() {
            return;
        }
        let mut regions = descendants(root)
            .take_while(|_| Instant::now() < deadline)
            .filter(|node| !rules.root_only || node.parent() == Some(root))
            .filter_map(|node| embedded_region(node, text, rules, false));
        for (grammar_name, range) in regions.by_ref().take(MAX_EMBEDDED_RANGES) {
            let limit = MAX_CAPTURES - result.captures.len();
            if limit == 0 {
                break;
            }
            let Some(grammar) = grammar(grammar_name) else {
                continue;
            };
            let key = (grammar_name.to_owned(), policy.query(grammar_name));
            if !self.embedded_queries.contains_key(&key) {
                let Ok(query) = Query::new(&grammar, &key.1) else {
                    result.complete = false;
                    continue;
                };
                if self.embedded_queries.len() >= MAX_CACHED {
                    self.embedded_queries.pop_first();
                }
                self.embedded_queries.insert(key.clone(), query);
            }
            let bytes = &text.as_bytes()[range.clone()];
            let Ok(tree) = parse_tree(&mut self.parser, &grammar, bytes, deadline) else {
                result.complete = false;
                break;
            };
            let (mut captures, complete) = query_captures(
                &self.embedded_queries[&key],
                tree.root_node(),
                bytes,
                0,
                limit,
                deadline,
            );
            if rich {
                result.complete &= self.highlights.enrich(
                    ParsedSource {
                        name: grammar_name,
                        grammar: &grammar,
                        root: tree.root_node(),
                        text: &text[range.clone()],
                    },
                    policy.embedded_rules(grammar_name),
                    &mut captures,
                    deadline,
                );
            }
            result.complete &= complete && captures.len() <= limit;
            captures.truncate(limit);
            for capture in &mut captures {
                capture.range.start += range.start;
                capture.range.end += range.start;
            }
            result.captures.extend(captures);
        }
        result.complete &= result.captures.len() < MAX_CAPTURES
            && regions.next().is_none()
            && Instant::now() < deadline;
        result.captures.sort_by_key(|capture| capture.range.start);
    }
}

/// Collect named ranges, including the inline grammars used in Markdown and web documents.
fn selection_nodes(
    parser: &mut Parser,
    language: &str,
    text: &str,
    root: Node<'_>,
    deadline: Instant,
) -> anyhow::Result<Vec<ByteRange>> {
    let mut ranges = Vec::new();
    append_selection_nodes(&mut ranges, root, 0, deadline)?;
    let rules = policy::defaults(language);
    if !rules.regions.is_empty() {
        let regions = descendants(root)
            .filter(|node| !rules.root_only || node.parent() == Some(root))
            .filter_map(|node| embedded_region(node, text, rules, true));
        for (language, region) in regions {
            let grammar = grammar(language).expect("built-in embedded selection grammar");
            let tree = parse_tree(parser, &grammar, &text.as_bytes()[region.clone()], deadline)?;
            append_selection_nodes(&mut ranges, tree.root_node(), region.start, deadline)?;
        }
    }
    Ok(ranges)
}

/// Add nonempty named nodes below `root`, translating them by `offset` before `deadline`.
fn append_selection_nodes(
    ranges: &mut Vec<ByteRange>,
    root: Node<'_>,
    offset: usize,
    deadline: Instant,
) -> anyhow::Result<()> {
    for node in descendants(root).filter(Node::is_named) {
        anyhow::ensure!(Instant::now() < deadline, "Syntax selection timed out");
        let start = offset + node.start_byte();
        let end = offset + node.end_byte();
        if start < end {
            anyhow::ensure!(ranges.len() < MAX_SELECTION_NODES, "Too many syntax nodes");
            ranges.push(ByteRange { start, end });
        }
    }
    Ok(())
}

/// Return query captures and parser recovery errors in UTF-8 byte coordinates.
fn capture(
    query: &Query,
    root: Node<'_>,
    doc: &DocumentSnapshot,
    deadline: Instant,
) -> anyhow::Result<SyntaxQuery> {
    let (captures, complete) =
        query_captures(query, root, doc.text.as_bytes(), 0, MAX_CAPTURES, deadline);
    anyhow::ensure!(Instant::now() < deadline, "Syntax query timed out");
    let diagnostics = descendants(root)
        .take_while(|_| Instant::now() < deadline)
        .filter(|node| node.is_error() || node.is_missing())
        .take(MAX_DIAGNOSTICS)
        .map(|node| Diagnostic {
            start: node.start_byte(),
            end: node.end_byte(),
            severity: DiagnosticSeverity::Error,
            message: if node.is_missing() {
                format!("Expected `{}`", node.kind())
            } else {
                "Unexpected syntax".into()
            },
        })
        .collect::<Vec<_>>();
    anyhow::ensure!(Instant::now() < deadline, "Syntax diagnostics timed out");
    Ok(SyntaxQuery {
        opening: doc.opening,
        revision: doc.revision,
        complete: complete && diagnostics.len() < MAX_DIAGNOSTICS,
        captures,
        diagnostics,
    })
}

/// Collect at most `limit` captures within the shared deadline, offset into the original text.
fn query_captures(
    query: &Query,
    root: Node<'_>,
    bytes: &[u8],
    offset: usize,
    limit: usize,
    deadline: Instant,
) -> (Vec<Capture>, bool) {
    query_captures_in(query, root, bytes, offset, limit, deadline, 0..bytes.len())
}

/// Restrict query traversal without discarding the enclosing lexical tree/context.
fn query_captures_in(
    query: &Query,
    root: Node<'_>,
    bytes: &[u8],
    offset: usize,
    limit: usize,
    deadline: Instant,
    range: Range<usize>,
) -> (Vec<Capture>, bool) {
    let mut cursor = QueryCursor::new();
    cursor.set_byte_range(range);
    cursor.set_match_limit(128);
    let mut progress = |_: &tree_sitter::QueryCursorState| {
        if Instant::now() < deadline {
            ControlFlow::Continue(())
        } else {
            ControlFlow::Break(())
        }
    };
    let options = QueryCursorOptions::new().progress_callback(&mut progress);
    let mut matches = cursor.captures_with_options(query, root, bytes, options);
    let mut captures = Vec::new();
    while captures.len() < limit {
        let Some((matched, index)) = matches.next() else {
            break;
        };
        let item = matched.captures[*index];
        captures.push(Capture {
            name: query.capture_names()[item.index as usize].into(),
            range: ByteRange {
                start: offset + item.node.start_byte(),
                end: offset + item.node.end_byte(),
            },
        });
    }
    drop(matches);
    let complete =
        captures.len() < limit && !cursor.did_exceed_match_limit() && Instant::now() < deadline;
    (captures, complete)
}

/// Keep the original node-list response for consumers of ParseDocument.
fn project_nodes(
    parser: &mut Parser,
    language: &str,
    doc: &DocumentSnapshot,
    root: Node<'_>,
    deadline: Instant,
) -> anyhow::Result<Value> {
    let (nodes, complete) = collect_nodes(root, 0, MAX_NODES);
    let mut result = json!({
        "opening": doc.opening, "revision": doc.revision, "cached": false,
        "complete": complete, "has_error": root.has_error(), "nodes": nodes
    });
    let rules = policy::defaults(language);
    if rules.outline {
        let (embedded, complete) = parse_embedded(parser, root, &doc.text, rules, deadline)?;
        result["embedded"] = Value::Array(embedded);
        result["embedded_complete"] = Value::Bool(complete);
    }
    Ok(result)
}

/// A combined request shares one time budget across its host and embedded grammars.
fn parse_tree(
    parser: &mut Parser,
    language: &Language,
    bytes: &[u8],
    deadline: Instant,
) -> anyhow::Result<Tree> {
    parser.set_language(language)?;
    anyhow::ensure!(Instant::now() < deadline, "Syntax parse timed out");
    let mut budget = |_: &tree_sitter::ParseState| {
        if Instant::now() >= deadline {
            ControlFlow::Break(())
        } else {
            ControlFlow::Continue(())
        }
    };
    let options = tree_sitter::ParseOptions::new().progress_callback(&mut budget);
    let tree = parser.parse_with_options(
        &mut |offset, _| &bytes[offset.min(bytes.len())..],
        None,
        Some(options),
    );
    let Some(tree) = tree else {
        parser.reset();
        anyhow::bail!("Syntax parse timed out");
    };
    anyhow::ensure!(Instant::now() < deadline, "Syntax parse timed out");
    Ok(tree)
}

/// Return nodes in source order without building a second stack of their children.
fn descendants(root: Node<'_>) -> impl Iterator<Item = Node<'_>> {
    let mut cursor = root.walk();
    let mut next = Some(root);
    std::iter::from_fn(move || {
        let node = next.take()?;
        if cursor.goto_first_child() {
            next = Some(cursor.node());
        } else {
            loop {
                if cursor.goto_next_sibling() {
                    next = Some(cursor.node());
                    break;
                }
                if !cursor.goto_parent() {
                    break;
                }
            }
        }
        Some(node)
    })
}

fn collect_nodes(root: Node<'_>, offset: usize, limit: usize) -> (Vec<Value>, bool) {
    let mut named = descendants(root).filter(Node::is_named);
    let nodes = named
        .by_ref()
        .take(limit)
        .map(|node| {
            json!({
                "kind": node.kind(), "start": offset + node.start_byte(),
                "end": offset + node.end_byte(), "error": node.is_error()
            })
        })
        .collect();
    (nodes, named.next().is_none())
}

/// Parse closed HTML regions without reading referenced files or executing their content.
fn parse_embedded(
    parser: &mut Parser,
    root: Node<'_>,
    text: &str,
    rules: &Rules,
    deadline: Instant,
) -> anyhow::Result<(Vec<Value>, bool)> {
    let mut regions = descendants(root)
        .filter(|node| !rules.root_only || node.parent() == Some(root))
        .filter_map(|node| embedded_region(node, text, rules, true));
    let mut remaining = MAX_NODES;
    let mut parsed = Vec::new();
    let mut all_complete = true;
    for (language, range) in regions.by_ref().take(MAX_EMBEDDED_RANGES) {
        let grammar = grammar(language).expect("built-in embedded grammar");
        let tree = parse_tree(parser, &grammar, &text.as_bytes()[range.clone()], deadline)?;
        let root = tree.root_node();
        let (nodes, complete) = collect_nodes(root, range.start, remaining);
        remaining -= nodes.len();
        all_complete &= complete;
        parsed.push(json!({
            "language": language, "start": range.start, "end": range.end,
            "complete": complete, "has_error": root.has_error(), "nodes": nodes
        }));
    }
    Ok((parsed, all_complete && regions.next().is_none()))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Exercise the same opt-in query and SDK projection used by compiled language plugins.
    #[test]
    fn provider_can_assign_a_specific_role_to_framework_syntax() {
        use nanobug_plugin_sdk::language::{DocumentFeatures, SyntaxKind};
        let query = format!("{HIGHLIGHT_QUERY_PREFIX}(property_identifier) @function.builtin");
        let doc = DocumentSnapshot {
            opening: 9,
            revision: 1,
            path: None,
            text: "app.special()".into(),
        };
        let result = Syntax::default()
            .run("javascript".into(), &doc, Projection::Query(&query))
            .unwrap();
        let query: SyntaxQuery = serde_json::from_value(result).unwrap();
        let spans = DocumentFeatures::from_captures(&doc.text, query.captures).highlights;
        assert!(
            spans
                .iter()
                .any(|s| &doc.text[s.range.start..s.range.end] == "special"
                    && s.kind == SyntaxKind::BuiltinFunction)
        );
    }

    /// Comment delimiters inherit the comment role, including nested documentation markers.
    #[test]
    fn rust_comment_delimiters_match_the_body() {
        use nanobug_plugin_sdk::language::{DocumentFeatures, SyntaxKind::*};
        let text = "//! inner\n/// outer\n// plain\n/*! inner */\n/** outer */\n/* plain */\n\
                    fn f() { let _ = !false; let _ = 4 / 2; }";
        let doc = DocumentSnapshot {
            opening: 1,
            revision: 0,
            path: None,
            text: text.into(),
        };
        let mut worker = Syntax::default();
        for source in ["", "[(line_comment) (block_comment)] @comment"] {
            let query = format!("{HIGHLIGHT_QUERY_PREFIX}{source}");
            let result = worker
                .run("rust".into(), &doc, Projection::Query(&query))
                .unwrap();
            let parsed: SyntaxQuery = serde_json::from_value(result).unwrap();
            let spans = DocumentFeatures::from_captures(text, parsed.captures).highlights;
            let kind_at = |offset| {
                spans
                    .iter()
                    .find(|s| s.range.start <= offset && offset < s.range.end)
                    .map(|s| s.kind)
            };
            for (comment, expected) in [
                ("//! inner", DocComment),
                ("/// outer", DocComment),
                ("// plain", Comment),
                ("/*! inner */", DocComment),
                ("/** outer */", DocComment),
                ("/* plain */", Comment),
            ] {
                let start = text.find(comment).unwrap();
                for offset in start..start + comment.len() {
                    assert_eq!(
                        kind_at(offset),
                        Some(expected),
                        "{comment} at byte {offset}"
                    );
                }
            }
            for token in ["!false", "/ 2"] {
                assert_eq!(kind_at(text.find(token).unwrap()), Some(Operator));
            }
        }
    }

    /// Verify representative tokens and their innermost style in each language family.
    #[test]
    fn rich_roles_reach_source_tokens_in_each_family() {
        use nanobug_plugin_sdk::language::{DocumentFeatures, SyntaxKind::*};
        let mut worker = Syntax::default();
        type TokenCase<'a> = (
            &'a str,
            &'a str,
            &'a [(&'a str, nanobug_plugin_sdk::language::SyntaxKind)],
        );
        let cases: &[TokenCase<'_>] = &[
            (
                "rust",
                r#"/// TODO explain
fn save<'a,T>(limit: usize) { let user = true; user.save(); user.name; println!("中\n"); 'outer: loop { break 'outer; } }"#,
                &[
                    ("TODO", TodoComment),
                    ("fn save", Keyword),
                    ("'a", Lifetime),
                    ("T>", TypeParameter),
                    ("limit", Parameter),
                    ("usize", BuiltinType),
                    ("user =", Variable),
                    ("true", Boolean),
                    ("save();", Method),
                    ("name;", Field),
                    ("println", Macro),
                    ("\\n", Escape),
                    ("'outer:", Label),
                ],
            ),
            (
                "rust",
                "struct Buf; impl Buf { fn reset(&mut self) {} }",
                &[("reset", Method)],
            ),
            (
                "python",
                "class User:\n    def __init__(self): pass\n    def save(self): pass\n",
                &[("__init__", Constructor), ("save", Method)],
            ),
            (
                "html",
                r#"<svg xml:lang="en"></svg>"#,
                &[("xml:lang", TagAttribute)],
            ),
            (
                "javascript",
                "const value = `prefix ${name}`; class Page { constructor() {} }",
                &[
                    ("${", Interpolation),
                    ("name", Variable),
                    ("constructor", Constructor),
                ],
            ),
            (
                "typescript",
                "class User { save(limit: number) { return limit + 42; } }",
                &[
                    ("User", Class),
                    ("save", Method),
                    ("limit:", Parameter),
                    ("return", Return),
                    ("+", Operator),
                    ("42", Number),
                ],
            ),
            (
                "tsx",
                "const v = <UserCard disabled />;",
                &[("UserCard", Component), ("disabled", TagAttribute)],
            ),
            (
                "vue",
                "<UserCard v-if=\"ok\" disabled></UserCard>",
                &[
                    ("UserCard", Component),
                    ("v-if", TemplateDirective),
                    ("disabled", TagAttribute),
                ],
            ),
            (
                "css",
                ".card { color: red; }",
                &[
                    (
                        "card",
                        nanobug_plugin_sdk::language::SyntaxKind::extension("css.selector")
                            .unwrap(),
                    ),
                    (
                        "color",
                        nanobug_plugin_sdk::language::SyntaxKind::extension("css.property")
                            .unwrap(),
                    ),
                ],
            ),
            (
                "sql",
                "SELECT u.name AS title FROM users AS u WHERE id = $1;",
                &[
                    (
                        "name",
                        nanobug_plugin_sdk::language::SyntaxKind::extension("sql.column").unwrap(),
                    ),
                    (
                        "title",
                        nanobug_plugin_sdk::language::SyntaxKind::extension("sql.alias").unwrap(),
                    ),
                    (
                        "users",
                        nanobug_plugin_sdk::language::SyntaxKind::extension("sql.table").unwrap(),
                    ),
                    (
                        "$1",
                        nanobug_plugin_sdk::language::SyntaxKind::extension("sql.parameter")
                            .unwrap(),
                    ),
                ],
            ),
            (
                "json",
                r#"{"name":"name","v":null}"#,
                &[(r#""name":"#, ConfigKey), ("null", Null)],
            ),
            ("toml", "port = 42", &[("port", ConfigKey), ("42", Number)]),
            (
                "yaml",
                "port: true",
                &[("port", ConfigKey), ("true", Boolean)],
            ),
            (
                "c",
                "#include <stdlib.h>\nint main(void) { return 0; }",
                &[("#include", Directive), ("return", Return)],
            ),
        ];
        let mut errors = Vec::new();
        for (i, &(language, text, expected)) in cases.iter().enumerate() {
            let doc = DocumentSnapshot {
                opening: i as u64,
                revision: 0,
                path: None,
                text: text.into(),
            };
            // Language-specific semantic roles come from the provider's query.
            let query = if language == "sql" {
                r#"(parameter) @sql.parameter
(_ alias: (identifier) @sql.alias)
(field (identifier) @sql.column)
(column_definition (identifier) @sql.column)
(relation (object_reference (identifier) @sql.table))"#
            } else {
                ""
            };
            let query = format!("{HIGHLIGHT_QUERY_PREFIX}{query}");
            let result = worker
                .run(language.into(), &doc, Projection::Query(&query))
                .unwrap();
            let result: SyntaxQuery = serde_json::from_value(result).unwrap();
            let features = DocumentFeatures::from_captures(text, result.captures);
            for &(fragment, kind) in expected {
                let offset = text.find(fragment).unwrap();
                let actual = features
                    .highlights
                    .iter()
                    .find(|s| s.range.start <= offset && offset < s.range.end)
                    .map(|s| s.kind);
                if actual != Some(kind) {
                    errors.push(format!(
                        "{language} {fragment:?}: {actual:?}, expected {kind:?}"
                    ));
                }
            }
        }
        assert!(errors.is_empty(), "{}", errors.join("\n"));
    }

    /// Return named ranges in original UTF-8 coordinates, including Markdown inline nodes.
    #[test]
    fn selection_uses_named_tree_sitter_nodes() {
        let mut syntax = Syntax::default();
        let cases = [
            (
                "rust",
                "fn run() { println!(\"中文\"); }",
                &["run", "\"中文\"", "中文"][..],
                "{",
            ),
            (
                "markdown",
                "# 标题\n\nSee **强调** and [中文](https://example.test).\n",
                &["**强调**", "中文", "https://example.test"][..],
                "**",
            ),
        ];
        for (language, text, expected, anonymous) in cases {
            let doc = DocumentSnapshot {
                path: None,
                opening: 0,
                revision: 0,
                text: text.into(),
            };
            let value = syntax
                .run(language.into(), &doc, Projection::Selection)
                .unwrap();
            let ranges: Vec<ByteRange> = serde_json::from_value(value).unwrap();
            let selected: Vec<&str> = ranges
                .iter()
                .map(|range| &text[range.start..range.end])
                .collect();
            for expected in expected {
                assert!(selected.contains(expected), "{language}: {selected:?}");
            }
            assert!(!selected.contains(&anonymous), "{language}: {selected:?}");
        }
    }

    /// The same outer query can opt in to embedded captures without changing diagnostics.
    #[test]
    fn markup_queries_include_inline_captures_only_when_requested() {
        let mut syntax = Syntax::default();
        let plain_query = "(tag_name) @type";
        let opt_in_query = "((document) (#set! nanobug.embedded)) (tag_name) @type";
        for (index, (language, text, expected)) in [
            (
                "html",
                "<p>世界</p><script>function hello() {}</script><style>p {color: red;}</style>",
                &[("function", "hello"), ("attribute", "color")][..],
            ),
            (
                "vue",
                "<template><p>世界</p></template><script setup lang=\"ts\">let value: number;</script>",
                &[("keyword", "let"), ("type", "number")][..],
            ),
            (
                "svelte",
                "<p>世界</p><script lang=\"ts\">let value: number;</script><style>p {color: red;}</style>",
                &[("type", "number"), ("attribute", "color")][..],
            ),
            (
                "astro",
                "---\nimport Card from './Card.astro';\n---\n<Card />",
                &[("keyword", "import"), ("string", "'./Card.astro'")][..],
            ),
            (
                "html",
                "<script type=\"application/json\">{\"name\": \"世界\", \"count\": 3}</script>",
                &[("string", "\"世界\""), ("constant", "3")][..],
            ),
        ]
        .into_iter()
        .enumerate()
        {
            let doc = DocumentSnapshot {
                opening: index as u64,
                revision: 0,
                path: None,
                text: text.into(),
            };
            let run = |syntax: &mut Syntax, query| -> SyntaxQuery {
                let result = syntax.run(language.into(), &doc, Projection::Query(query)).unwrap();
                serde_json::from_value(result).unwrap()
            };
            let plain = run(&mut syntax, plain_query);
            let with_embedded = run(&mut syntax, opt_in_query);
            assert!(plain.complete && with_embedded.complete, "{language}");
            assert!(plain.diagnostics.is_empty() && with_embedded.diagnostics.is_empty());
            assert!(!plain.captures.is_empty(), "{language}");
            assert!(plain.captures.iter().all(|outer| {
                with_embedded.captures.iter().any(|capture| {
                    capture.name == outer.name && capture.range == outer.range
                })
            }));
            for (name, value) in expected {
                let matches = |capture: &Capture| {
                    capture.name == *name && text.get(capture.range.start..capture.range.end) == Some(value)
                };
                assert!(!plain.captures.iter().any(matches), "{language}: {value}");
                assert!(with_embedded.captures.iter().any(matches), "{language}: {value}");
            }
        }
    }
}
