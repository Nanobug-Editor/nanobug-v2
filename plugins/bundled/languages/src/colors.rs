use super::policy;
use nanobug_plugin_sdk::language::{
    SyntaxKind::{self, *},
    policy::Rules,
};
use tree_sitter::Node;

pub fn atomic(node: Node<'_>) -> bool {
    matches!(
        node.kind(),
        "lifetime" | "label" | "regex" | "regex_literal"
    )
}

/// Query data is provided by the grammar versions already linked into the worker.
pub fn builtin_query(name: &str) -> std::borrow::Cow<'static, str> {
    use std::borrow::Cow;
    let source = match name {
        "rust" => tree_sitter_rust::HIGHLIGHTS_QUERY,
        "javascript" => tree_sitter_javascript::HIGHLIGHT_QUERY,
        "javascriptreact" | "jsx" => {
            return Cow::Owned(
                [
                    tree_sitter_javascript::HIGHLIGHT_QUERY,
                    tree_sitter_javascript::JSX_HIGHLIGHT_QUERY,
                ]
                .join("\n"),
            );
        }
        "typescript" | "tsx" => {
            let jsx = if name == "tsx" {
                tree_sitter_javascript::JSX_HIGHLIGHT_QUERY
            } else {
                ""
            };
            return Cow::Owned(
                [
                    tree_sitter_javascript::HIGHLIGHT_QUERY,
                    tree_sitter_typescript::HIGHLIGHTS_QUERY,
                    jsx,
                ]
                .join("\n"),
            );
        }
        "c" => tree_sitter_c::HIGHLIGHT_QUERY,
        "cpp" => {
            return Cow::Owned(
                [
                    tree_sitter_c::HIGHLIGHT_QUERY,
                    tree_sitter_cpp::HIGHLIGHT_QUERY,
                ]
                .join("\n"),
            );
        }
        "css" => tree_sitter_css::HIGHLIGHTS_QUERY,
        "html" | "vue" | "vue-template" => tree_sitter_html::HIGHLIGHTS_QUERY,
        "go" => tree_sitter_go::HIGHLIGHTS_QUERY,
        "java" => tree_sitter_java::HIGHLIGHTS_QUERY,
        "csharp" => tree_sitter_c_sharp::HIGHLIGHTS_QUERY,
        "lua" => tree_sitter_lua::HIGHLIGHTS_QUERY,
        "php" => tree_sitter_php::HIGHLIGHTS_QUERY,
        "python" => tree_sitter_python::HIGHLIGHTS_QUERY,
        "ruby" => tree_sitter_ruby::HIGHLIGHTS_QUERY,
        "sql" => tree_sitter_sequel::HIGHLIGHTS_QUERY,
        "json" => tree_sitter_json::HIGHLIGHTS_QUERY,
        "toml" => tree_sitter_toml_ng::HIGHLIGHTS_QUERY,
        "yaml" => tree_sitter_yaml::HIGHLIGHTS_QUERY,
        "svelte" => tree_sitter_svelte_ng::HIGHLIGHTS_QUERY,
        _ => "",
    };
    Cow::Borrowed(source)
}

pub fn symbol_kind(symbol: &str) -> Option<SyntaxKind> {
    Some(match symbol {
        "method" => Method,
        "class" => Class,
        "struct" | "union" => Struct,
        "trait" | "interface" => Interface,
        "enum" => Enum,
        "variant" => EnumMember,
        "mod" | "namespace" | "module" => Module,
        "macro" => Macro,
        "const" => Constant,
        "fn" | "function" => Function,
        _ => return None,
    })
}

/// Translate grammar naming conventions to editor roles before resolving overlapping captures.
pub fn grammar_role(rules: &Rules, name: &str, value: &str) -> Option<SyntaxKind> {
    if let Some(role) = rules.captures.get(name) {
        return Some(*role);
    }
    Some(match name {
        "keyword" => keyword(value).unwrap_or(Keyword),
        "property" | "field" | "property.definition" => Field,
        "escape" | "constant.character.escape" => Escape,
        "string.regex" | "regex" => Regexp,
        "function.call" | "function.definition" => Function,
        "method" | "method.call" | "function.method.call" => Method,
        "parameter" => Parameter,
        "namespace" => Module,
        "conditional" => Conditional,
        "float" => Float,
        "integer" | "constant.numeric" => Number,
        "constant.builtin" => match value {
            "true" | "false" | "True" | "False" => Boolean,
            "null" | "nil" | "None" | "undefined" => Null,
            _ => Constant,
        },
        "type.qualifier" | "storageclass" | "keyword.storage" => Modifier,
        "keyword.operator" => Operator,
        "tag.delimiter" => Bracket,
        _ => SyntaxKind::from_capture(name)
            .or_else(|| name.strip_prefix("keyword.").map(|_| Keyword))?,
    })
}

/// Keyword tokens are already identified by the grammar; identifiers with the same spelling are untouched.
fn keyword(word: &str) -> Option<SyntaxKind> {
    Some(match word {
        "if" | "else" | "elif" | "elsif" | "then" | "match" | "switch" | "case" | "when"
        | "unless" => Conditional,
        "for" | "while" | "do" | "loop" | "until" | "break" | "continue" | "foreach" => Repeat,
        "return" | "yield" => Return,
        "import" | "export" | "use" | "from" | "package" | "using" => Import,
        "try" | "catch" | "except" | "finally" | "raise" | "throw" | "throws" | "rescue" => {
            Exception
        }
        "pub" | "public" | "private" | "protected" | "static" | "readonly" | "mut" | "async"
        | "abstract" | "final" | "const" => Modifier,
        _ => return None,
    })
}

/// Classify grammar nodes whose semantic role depends on their parent, field or spelling.
pub fn contextual(rules: &Rules, node: Node<'_>, value: &str) -> Option<(u8, SyntaxKind)> {
    let parent = node.parent()?;
    let p = parent.kind();
    let k = node.kind();
    if let Some(role) = policy::contextual(rules, node, value) {
        return Some((8, role));
    }
    // Grammars can expose delimiters as anonymous children, including the third
    // character of a documentation marker. Keep the enclosing comment's role.
    if !node.is_named()
        && matches!(
            p,
            "comment"
                | "line_comment"
                | "block_comment"
                | "inner_doc_comment_marker"
                | "outer_doc_comment_marker"
        )
    {
        return None;
    }
    if matches!(
        p,
        "lifetime" | "label" | "escape_sequence" | "attribute_name"
    ) {
        return None;
    }
    let role = match k {
        "escape_sequence" | "escape_character" => Escape,
        "regex" | "regex_literal" | "regex_pattern" => Regexp,
        "char_literal" | "character_literal" | "character" => Character,
        "integer_literal"
        | "integer_value"
        | "integer"
        | "int_literal"
        | "decimal_integer_literal"
        | "hex_integer_literal"
        | "number_literal"
        | "number" => number_kind(value),
        "float" | "float_literal" | "floating_point_literal" | "float_value" => Float,
        "true" | "false" | "boolean" | "boolean_literal" | "boolean_scalar" | "keyword_true"
        | "keyword_false" => Boolean,
        "none" | "null" | "nil" | "null_literal" | "undefined" | "null_scalar" | "keyword_null" => {
            Null
        }
        "self" | "this" | "super" => BuiltinVariable,
        "lifetime" => Lifetime,
        "label" | "statement_identifier" => Label,
        "primitive_type" | "predefined_type" => BuiltinType,
        "tag_name" => tag(rules, value),
        "line_comment" | "block_comment" | "comment"
            if value.starts_with("///")
                || value.starts_with("//!")
                || value.starts_with("/**")
                || value.starts_with("/*!") =>
        {
            DocComment
        }
        "identifier"
        | "field_identifier"
        | "property_identifier"
        | "type_identifier"
        | "shorthand_property_identifier"
        | "simple_identifier"
        | "name" => {
            return identifier_role(rules, node, parent, value);
        }
        _ if !node.is_named()
            && matches!(
                p,
                "template_substitution" | "interpolation" | "interpolation_expression"
            )
            && matches!(value, "$" | "#" | "{" | "}") =>
        {
            Interpolation
        }
        _ if !node.is_named() && matches!(value, "${" | "#{") => Interpolation,
        _ if !node.is_named() && matches!(value, "(" | ")" | "[" | "]" | "{" | "}") => Bracket,
        _ if !node.is_named() && matches!(value, "," | ";" | ":" | "." | "::") => Delimiter,
        _ if !node.is_named()
            && !value.is_empty()
            && value.len() <= 4
            && value.bytes().all(|b| b"+-*/%=!&|^<>?~".contains(&b)) =>
        {
            return Some((3, Operator));
        }
        _ if !node.is_named() => keyword(value)?,
        _ => return None,
    };
    Some((8, role))
}

/// Exponent letters inside a hexadecimal integer are digits.
fn number_kind(value: &str) -> SyntaxKind {
    let unsigned = value.trim_start_matches(['+', '-']);
    let exponent = if unsigned.starts_with("0x") || unsigned.starts_with("0X") {
        ['p', 'P']
    } else {
        ['e', 'E']
    };
    if unsigned.contains('.') || unsigned.contains(exponent) {
        Float
    } else {
        Number
    }
}

/// Resolve identifiers by their grammar fields and declaration scope.
fn identifier_role(
    rules: &Rules,
    node: Node<'_>,
    parent: Node<'_>,
    value: &str,
) -> Option<(u8, SyntaxKind)> {
    let p = parent.kind();
    let k = node.kind();
    let field = |name| parent.child_by_field_name(name) == Some(node);
    let role = if matches!(
        p,
        "jsx_opening_element" | "jsx_closing_element" | "jsx_self_closing_element"
    ) && field("name")
    {
        tag(rules, value)
    } else if p == "jsx_attribute" {
        TagAttribute
    } else if p == "type_parameter" {
        TypeParameter
    } else if p == "enum_member_declaration"
        || p == "enum_assignment" && field("name")
        || p == "enum_body"
    {
        EnumMember
    } else if matches!(
        p,
        "required_parameter"
            | "optional_parameter"
            | "formal_parameter"
            | "parameter_declaration"
            | "parameter"
            | "typed_parameter"
            | "parameters"
            | "formal_parameters"
            | "lambda_parameters"
            | "closure_parameters"
    ) && !field("type")
        && !field("value")
        && k != "type_identifier"
    {
        Parameter
    } else if field("name")
        && matches!(
            p,
            "constructor_declaration" | "primary_constructor" | "secondary_constructor"
        )
    {
        Constructor
    } else if field("name")
        && (matches!(
            p,
            "method_definition" | "method_declaration" | "method_signature"
        ) || policy::member(rules, parent))
    {
        if rules.constructors.iter().any(|name| name == value) {
            Constructor
        } else {
            Method
        }
    } else if matches!(p, "new_expression" | "object_creation_expression")
        && (field("constructor") || field("type"))
    {
        Constructor
    } else if p == "namespace_declaration" && field("name") {
        Module
    } else if p == "class_declaration" && field("name") {
        Class
    } else if p == "interface_declaration" && field("name") {
        Interface
    } else if p == "enum_declaration" && field("name") {
        Enum
    } else if matches!(
        p,
        "field_expression" | "member_expression" | "selector_expression" | "attribute"
    ) && (field("field") || field("property") || field("attribute"))
    {
        if parent
            .parent()
            .is_some_and(|n| n.child_by_field_name("function") == Some(parent))
        {
            Method
        } else {
            Field
        }
    } else if matches!(k, "field_identifier" | "property_identifier") {
        return Some((3, Field));
    } else if k == "type_identifier" {
        return Some((1, Type));
    } else {
        return Some((0, Variable));
    };
    Some((8, role))
}

fn tag(rules: &Rules, value: &str) -> SyntaxKind {
    if value.starts_with(char::is_uppercase)
        || value.contains('-')
        || rules
            .component_prefixes
            .iter()
            .any(|prefix| value.starts_with(prefix))
    {
        Component
    } else {
        Tag
    }
}
