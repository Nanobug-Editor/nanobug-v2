//! Generate the checked-in reference from real registrations. No window, user
//! settings, installed extensions, credentials or live workspace is involved.
use super::initial_registry;
use crate::grid::workspace::keymap;
use nanobug::{
    commands::{
        Definition, History, OriginKind, Parameter, Repeat, Risk, TargetKind, Type, Visibility,
    },
    vim::EditorCommand,
};
use serde_json::json;
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt::Write,
    fs,
    path::Path,
};

type Catalog = BTreeMap<String, BTreeMap<String, String>>;
type Keys = BTreeMap<String, BTreeMap<String, BTreeSet<String>>>;

fn label<'a>(messages: &'a Catalog, name: &str) -> &'a str {
    let (section, name) = name.split_once('.').expect("localized command title");
    messages
        .get(section)
        .and_then(|m| m.get(name))
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| panic!("missing title {section}.{name}"))
}

fn code(value: &str) -> String {
    let ticks = "`".repeat(value.split(|c| c != '`').map(str::len).max().unwrap_or(0) + 1);
    let pad = if value.starts_with('`') || value.ends_with('`') {
        " "
    } else {
        ""
    };
    format!("{ticks}{pad}{}{pad}{ticks}", value.replace('|', "\\|"))
}

fn title(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('|', "\\|")
        .replace('`', "\\`")
        .replace('\n', " ")
}

fn kind(ty: &Type) -> String {
    match ty {
        Type::Unit => "无".into(),
        Type::Bool => "布尔".into(),
        Type::String => "文本".into(),
        Type::Unsigned => "非负整数".into(),
        Type::Integer => "整数".into(),
        Type::Number => "数值".into(),
        Type::Json => "JSON".into(),
        Type::Choice(items)
            if items
                .iter()
                .map(String::as_str)
                .eq(EditorCommand::ALL.iter().map(|cmd| cmd.id)) =>
        {
            "[Vim 操作](#vim-操作参数)".into()
        }
        Type::Choice(items) => items
            .iter()
            .map(|s| code(s))
            .collect::<Vec<_>>()
            .join(" / "),
        Type::List(inner) => format!("列表〈{}〉", kind(inner)),
        Type::Object(fields) => format!("对象 {{{}}}", params(fields)),
        Type::Sensitive { inner, permission } => {
            format!("受保护的{}（需 {}）", kind(inner), code(permission))
        }
    }
}

fn params(fields: &[Parameter]) -> String {
    if fields.is_empty() {
        return "—".into();
    }
    fields
        .iter()
        .map(|p| {
            let mut s = code(&p.name);
            if p.required {
                s.push_str(" 必填");
            }
            write!(s, " {}", kind(&p.kind)).unwrap();
            if !p.kind.is_sensitive() {
                if let Some(v) = &p.default {
                    write!(s, " = {}", code(&v.to_string())).unwrap();
                }
                for (v, level) in &p.risks {
                    write!(s, "（{} 时{}风险）", code(&v.to_string()), risk(*level)).unwrap();
                }
            }
            s
        })
        .collect::<Vec<_>>()
        .join("，")
}

fn risk(level: Risk) -> &'static str {
    match level {
        Risk::Low => "低",
        Risk::Medium => "中",
        Risk::High => "高",
        Risk::Unknown => "未分类",
    }
}

fn target(def: &Definition) -> String {
    let scope = match def.target {
        TargetKind::Global => "全局",
        TargetKind::Project => "项目",
        TargetKind::Pane => "窗格",
        TargetKind::Document => "文档",
        TargetKind::File => "文件",
        TargetKind::FileSelection => "文件选择",
        TargetKind::Focused => "焦点",
    };
    let visibility = match def.visibility {
        Visibility::Internal => " · 内部",
        Visibility::Workspace => " · 工作区",
        Visibility::User => "",
        Visibility::Public => " · 公开",
    };
    let repeat = if def.repeat == Repeat::Allowed {
        " · 连按"
    } else {
        ""
    };
    let undo = match &def.history {
        History::None => String::new(),
        History::Undoable(group) => format!(" · 可撤销 {}", code(group)),
        History::Conditional(group) => format!(" · 条件撤销 {}", code(group)),
        History::Irreversible => " · 不可撤销".into(),
    };
    let mut summary = format!("{scope}{visibility} · {}风险{repeat}{undo}", risk(def.risk));
    if !matches!(def.result, Type::Unit) {
        write!(summary, " · 返回{}", kind(&def.result)).unwrap();
    }
    summary
}

fn access(def: &Definition) -> String {
    let mut sources = def
        .sources
        .iter()
        .map(|origin| match origin {
            OriginKind::User => "用户",
            OriginKind::Macro => "宏",
            OriginKind::Composite => "组合命令",
            OriginKind::Plugin => "插件",
            OriginKind::Background => "后台",
        })
        .collect::<Vec<_>>()
        .join("、");
    if sources.is_empty() {
        sources.push('无');
    }
    for permission in &def.permissions {
        write!(sources, " · {}", code(permission)).unwrap();
    }
    sources
}

fn defaults() -> Keys {
    let mut keys = Keys::new();
    for b in keymap::defaults() {
        if let Some(id) = b.command
            && b.enabled
        {
            // A key can have different meanings in different grammar slots.
            // Keep its argument preset and collect the physical spellings once.
            let preset = if matches!(id.as_str(), "picker.vim" | "command_history.edit") {
                b.args["operation"].as_str().unwrap().to_owned()
            } else if b.args == json!({}) {
                String::new()
            } else {
                b.args.to_string()
            };
            keys.entry(id)
                .or_default()
                .entry(preset)
                .or_default()
                .insert(keymap::key_label(&b.keys));
        }
    }
    keys
}

fn shortcuts(keys: &Keys, id: &str, operation: Option<&str>) -> String {
    let Some(presets) = keys.get(id) else {
        return "—".into();
    };
    if operation.is_none() && matches!(id, "picker.vim" | "command_history.edit") {
        return "[按操作查找](#vim-操作参数)".into();
    }
    let mut entries = Vec::new();
    for (preset, spellings) in presets {
        if operation.is_some_and(|op| op != preset) {
            continue;
        }
        let mut s = spellings
            .iter()
            .map(|key| code(key))
            .collect::<Vec<_>>()
            .join(" / ");
        if operation.is_none() && !preset.is_empty() {
            write!(s, " {}", code(preset)).unwrap();
        }
        entries.push(s);
    }
    if entries.is_empty() {
        "—".into()
    } else {
        entries.join("，")
    }
}

// Use a separate namespace for the native panel grammar so it is easy to
// distinguish from editor Vim commands and the smaller panel action group.
fn group(id: &str) -> &str {
    if id.starts_with("panel.vim.") {
        "panel.vim"
    } else {
        id.split_once('.').unwrap().0
    }
}

fn render() -> String {
    let zh: Catalog = toml::from_str(include_str!(concat!(
        env!("NANOBUG_WORKSPACE_DIR"),
        "/assets/i18n/zh-CN.toml"
    )))
    .unwrap();
    let en: Catalog = toml::from_str(include_str!(concat!(
        env!("NANOBUG_WORKSPACE_DIR"),
        "/assets/i18n/en.toml"
    )))
    .unwrap();
    let localized = |name: &str| {
        label(&en, name);
        title(label(&zh, name))
    };
    let registry = initial_registry();
    let keys = defaults();
    let mut groups = BTreeMap::<_, Vec<_>>::new();
    let mut internal = 0;
    let mut aliases = 0;
    let total = registry.definitions().count();
    for def in registry.definitions() {
        groups.entry(group(&def.id)).or_default().push(def);
        internal += usize::from(def.visibility == Visibility::Internal);
        aliases += def.aliases.len();
    }
    let mut doc = String::from(
        "# 内置命令参考\n\n<!-- 由 command_reference_matches_registry 生成，修改注册表后按文末说明更新。 -->\n\n",
    );
    writeln!(doc, "共 **{total}** 条宿主命令，其中 **{internal}** 条仅供内部调用。另有 **{aliases}** 个别名。\n").unwrap();
    doc.push_str("在命令面板中按名称或 ID 搜索命令。要换绑按键，请打开 [快捷键设置](../guide/shortcuts.md)。插件运行时注册的命令、个人组合命令和项目覆盖请在当前项目中查看。\n\n");
    doc.push_str("- **默认键**汇总 Windows 内置方案的按键和参数预设。空格分隔连续按键，斜线分隔不同按法。破折号表示此 ID 没有直接的默认绑定。焦点、模式、前缀和条件决定当前能否使用。\n");
    doc.push_str("- **参数**标出必填项和默认值。别名沿用主命令的其余参数，箭头后列出固定参数。受保护的值由宿主提供。\n");
    doc.push_str("- **目标与行为**列出作用范围、基础风险、长按重复和撤销规则。有返回值的命令会标出类型。内部命令不能直接绑定。\n");
    doc.push_str("- **来源与权限**列出注册时声明的调用来源和所需权限。调用链中每一层都须符合来源、可见性和权限要求。特定参数、目标或后续操作可能需要额外授权。别名沿用主命令的规则。详见[操作入口与默认行为](../architecture/operation_inventory.md)。\n\n");
    doc.push_str("## 按前缀查找\n\n");
    let links = groups
        .iter()
        .map(|(name, entries)| format!("[{name}](#{})（{}）", name.replace('.', ""), entries.len()))
        .collect::<Vec<_>>()
        .join(" · ");
    writeln!(doc, "{links} · [Vim 操作参数](#vim-操作参数)").unwrap();
    for (namespace, mut entries) in groups {
        entries.sort_by_key(|def| &def.id);
        writeln!(doc, "\n## {namespace}\n").unwrap();
        doc.push_str(
            "| 命令 ID | 操作 | 默认键 | 参数 | 目标与行为 | 来源与权限 |\n| --- | --- | --- | --- | --- | --- |\n",
        );
        for def in entries {
            writeln!(
                doc,
                "| {} | {} | {} | {} | {} | {} |",
                code(&def.id),
                localized(&def.name),
                shortcuts(&keys, &def.id, None),
                params(&def.parameters),
                target(def),
                access(def)
            )
            .unwrap();
            for alias in &def.aliases {
                writeln!(
                    doc,
                    "| {} | {} | {} | → {} {} | 别名 | 同主命令 |",
                    code(&alias.id),
                    localized(def.name_for(&alias.id, &json!({}))),
                    shortcuts(&keys, &alias.id, None),
                    code(&def.id),
                    code(&alias.preset.to_string())
                )
                .unwrap();
            }
        }
    }
    doc.push_str("\n## Vim 操作参数\n\n文件预览用 `picker.vim`，命令历史用 `command_history.edit`。两者的 `operation` 参数使用下表的 ID。只读限制和 Vim 语法位置仍生效。原生插件面板使用 [panel.vim](#panelvim) 下的独立命令。\n\n");
    doc.push_str(
        "| 操作 ID | 操作 | 文件预览默认键 | 命令历史默认键 |\n| --- | --- | --- | --- |\n",
    );
    let mut operations = EditorCommand::ALL.iter().collect::<Vec<_>>();
    operations.sort_by_key(|cmd| cmd.id);
    for cmd in operations {
        writeln!(
            doc,
            "| {} | {} | {} | {} |",
            code(cmd.id),
            localized(cmd.title),
            shortcuts(&keys, "picker.vim", Some(cmd.id)),
            shortcuts(&keys, "command_history.edit", Some(cmd.id))
        )
        .unwrap();
    }
    doc.push_str("\n## 更新方式\n\n此页由宿主注册表和默认绑定生成。请按[测试说明](../development/testing.md#内置命令参考)重新生成并验证。\n");
    doc
}

#[test]
fn command_reference_matches_registry() {
    let path = Path::new(env!("NANOBUG_WORKSPACE_DIR")).join("docs/reference/commands.md");
    let doc = render();
    if cfg!(windows) && std::env::var("NANOBUG_UPDATE_COMMAND_REFERENCE").as_deref() == Ok("1") {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, &doc).unwrap();
    }
    let checked = fs::read_to_string(&path)
        .expect("read docs/reference/commands.md")
        .replace("\r\n", "\n");
    if cfg!(windows) {
        if doc != checked {
            let line = doc
                .lines()
                .zip(checked.lines())
                .take_while(|(a, b)| a == b)
                .count()
                + 1;
            panic!(
                "stale docs/reference/commands.md at line {line}; regenerate using docs/development/testing.md"
            );
        }
    } else {
        // Key names and platform bindings differ. Check declarations everywhere.
        let ids = checked
            .lines()
            .filter_map(|line| line.strip_prefix("| `")?.split_once("` |").map(|p| p.0))
            .collect::<BTreeSet<_>>();
        for def in initial_registry().definitions() {
            assert!(ids.contains(def.id.as_str()), "missing {}", def.id);
            for alias in &def.aliases {
                assert!(ids.contains(alias.id.as_str()), "missing {}", alias.id);
            }
        }
    }
}
