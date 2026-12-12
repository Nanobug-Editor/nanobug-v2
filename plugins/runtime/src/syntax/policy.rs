//! Interpret provider metadata without branching on grammar names. Built-in projections and
//! old queries have no caller-supplied policy and use the frozen grammar defaults.
use nanobug_plugin_sdk::language::policy::{INJECTIONS, Injections, RULES, Rules};
use std::{collections::BTreeMap, sync::LazyLock};

static DEFAULTS: LazyLock<BTreeMap<String, Rules>> = LazyLock::new(|| {
    serde_json::from_str(nanobug_bundled_languages::DEFAULTS)
        .expect("grammar profiles")
});
static EMBEDDED: LazyLock<Injections> = LazyLock::new(|| {
    serde_json::from_str(nanobug_bundled_languages::INJECTIONS)
        .expect("embedded profiles")
});
static EMPTY: LazyLock<Rules> = LazyLock::new(Rules::default);

pub(super) fn defaults(name: &str) -> &'static Rules {
    DEFAULTS.get(name).unwrap_or(&EMPTY)
}

pub(super) struct Policy {
    rules: Option<Rules>,
    embedded: Option<Injections>,
}

impl Policy {
    pub(super) fn read(source: &str) -> anyhow::Result<Self> {
        let mut policy = Self {
            rules: None,
            embedded: None,
        };
        for line in source.lines().take_while(|line| line.starts_with(';')) {
            if let Some(body) = line.strip_prefix(RULES) {
                policy.rules = Some(serde_json::from_str(body)?);
            } else if let Some(body) = line.strip_prefix(INJECTIONS) {
                let injections: Injections = serde_json::from_str(body)?;
                // Repeated references cannot expand a tiny request into a large query.
                for indices in injections.queries.values() {
                    let mut size = 0;
                    for &index in indices {
                        let fragment = injections
                            .fragments
                            .get(index)
                            .ok_or_else(|| anyhow::anyhow!("Invalid query fragment"))?;
                        size += fragment.len() + 1;
                        anyhow::ensure!(size <= 8192, "Embedded query exceeds size limit");
                    }
                }
                policy.embedded = Some(injections);
            }
        }
        Ok(policy)
    }

    pub(super) fn rules(&self, name: &str) -> &Rules {
        self.rules.as_ref().unwrap_or_else(|| defaults(name))
    }
    pub(super) fn embedded_rules(&self, name: &str) -> &Rules {
        self.embedded
            .as_ref()
            .and_then(|data| data.rules.get(name))
            .unwrap_or_else(|| defaults(name))
    }
    pub(super) fn query(&self, name: &str) -> String {
        let data = self.embedded.as_ref().unwrap_or(&EMBEDDED);
        data.queries
            .get(name)
            .into_iter()
            .flatten()
            .map(|&index| data.fragments[index].as_str())
            .collect::<Vec<_>>()
            .join("\n")
    }
}

#[cfg(test)]
mod tests {
    use super::super::{DocumentSnapshot, Projection, Syntax, SyntaxQuery};
    use nanobug_plugin_sdk::language::HIGHLIGHT_QUERY_PREFIX;
    use serde_json::json;

    #[test]
    fn providers_sharing_a_grammar_keep_separate_roles_and_embedded_queries() {
        let mut parser = Syntax::default();
        let doc = DocumentSnapshot {
            opening: 3,
            revision: 1,
            path: None,
            text: "<script>let sample = 1;</script>".into(),
        };
        for role in ["function.builtin", "constructor", "function.builtin"] {
            let source = format!(
                "{HIGHLIGHT_QUERY_PREFIX}; nanobug:rules {}\n; nanobug:injections {}\n((document) (#set! nanobug.embedded))",
                json!({"nodes":{"tag_name":"module"}, "regions":{"script_element":{"paired":true,"grammar":"javascript"}}}),
                json!({"fragments":[format!("(identifier) @{role}")],"queries":{"javascript":[0]}})
            );
            let result = parser
                .run("html".into(), &doc, Projection::Query(&source))
                .unwrap();
            let query: SyntaxQuery = serde_json::from_value(result).unwrap();
            let has = |name: &str, token: &str| {
                query
                    .captures
                    .iter()
                    .any(|c| c.name == name && &doc.text[c.range.start..c.range.end] == token)
            };
            assert!(has(role, "sample"));
            assert!(has("module", "script"));
        }
    }

    #[test]
    fn invalid_references_and_overlong_expansions_fail_before_compilation() {
        let data = |fragments: Vec<String>, indices: Vec<usize>| {
            format!(
                "; nanobug:injections {}",
                json!({"fragments":fragments,"queries":{"guest":indices}})
            )
        };
        assert!(super::Policy::read(&data(vec![], vec![2])).is_err());
        assert!(super::Policy::read(&data(vec!["x".repeat(1024)], vec![0; 9])).is_err());
    }
}
