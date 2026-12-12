use nanobug_plugin_sdk::language::policy::Rules;
use tree_sitter::Node;
pub(super) fn member(rules: &Rules, declaration: Node<'_>) -> bool {
    rules.members.iter().any(|path| {
        let mut cursor = Some(declaration);
        !path.is_empty()
            && path.iter().all(|kind| {
                let Some(node) = cursor else { return false };
                cursor = node.parent();
                kind == "*" || kind == node.kind()
            })
    })
}

pub(super) fn contextual(
    rules: &Rules,
    node: Node<'_>,
    value: &str,
) -> Option<nanobug_plugin_sdk::language::SyntaxKind> {
    let parent = node.parent()?;
    for rule in &rules.roles {
        if rule.node.as_ref().is_some_and(|name| name != node.kind())
            || rule.anonymous && (node.is_named() || value.len() < 2)
            || !rule.parents.is_empty() && !rule.parents.iter().any(|name| name == parent.kind())
            || rule
                .field
                .as_ref()
                .is_some_and(|field| parent.child_by_field_name(field.as_str()) != Some(node))
            || !rule.prefixes.is_empty()
                && !rule.prefixes.iter().any(|prefix| value.starts_with(prefix))
        {
            continue;
        }
        return Some(rule.role);
    }
    rules.nodes.get(node.kind()).copied()
}
