//! Settings panes with a category tree, typed form controls and a shared draft.

use crate::ui::components::grid_view::GridView;

mod caret;
mod code;
mod confirmation;
mod input;
mod intents;
pub(in crate::grid) use intents::{Intent, Legend, LineEdit, Movement, Region};
mod controls;
mod selector;
mod view;

use crate::ui::components::{
    grid_button_row::{ButtonSlot, GridButtonRow},
    grid_text_field::GridTextField,
};
use crate::{
    grid::render::{Metrics, Panel},
    ui::{
        components::{grid_shortcut::GridShortcut, grid_tree::GridTree},
        ime::Composition,
    },
};
use gpui::{App, AppContext, Entity};
use nanobug::i18n;
use nanobug_ui_model::reactive::{Computed, State, batch};
use serde_json::Value;
use std::collections::HashSet;

pub(in crate::grid) use caret::CursorRegion;

/// A stable stored choice and its localized caption.
#[derive(Clone, Debug)]
pub(in crate::grid) struct Choice {
    pub id: String,
    pub label: String,
}

/// The shape of an editable setting, including constraints used by both input and painting.
#[derive(Clone, Debug)]
pub(in crate::grid) enum Kind {
    /// Read-only diagnostics for an owner that cannot load its configuration.
    Notice,
    /// Read-only storage or configuration information.
    Info,
    Toggle,
    Select(Vec<Choice>),
    Multi(Vec<Choice>),
    Number {
        min: i64,
        max: i64,
    },
    /// A missing numeric override inherits its parent's preset value.
    OptionalNumber {
        min: i64,
        max: i64,
    },
    Decimal {
        min: i64,
        max: i64,
    },
    Text,
    /// 本机可执行文件字符串，带显式浏览与单次识别操作。
    Executable(nanobug::plugins::executable_setting::ExecutableSetting),
    /// Multi-line JavaScript edited in the form's scrolling viewport.
    Code,
    /// Optional RGB foreground with a live preview of the inherited theme color.
    Color {
        inherited: Option<u32>,
    },
}

/// An opening-time read of one setting and its system default.
#[derive(Clone, Debug)]
pub(in crate::grid) struct Field {
    pub id: String,
    pub label: String,
    pub kind: Kind,
    pub value: Value,
    pub default: Value,
}

/// A single apply scope, located by its stable ID and localized tree path.
#[derive(Clone, Debug)]
pub(in crate::grid) struct Page {
    pub id: String,
    pub path: Vec<String>,
    pub fields: Vec<Field>,
}

/// Only these actions leave the window model and can perform persistent writes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::grid) enum Action {
    Cancel,
    Apply,
    Confirm,
    Shortcuts,
    BrowseExecutable,
    DetectExecutable,
    AcceptCleanup,
    DismissCleanup,
}

/// 程序路径后台操作捕获的字段身份，避免异步结果落到另一行。
pub(in crate::grid) struct ExecutableField {
    pub page: String,
    pub id: String,
    pub declaration: nanobug::plugins::executable_setting::ExecutableSetting,
    pub path: String,
}

fn navigation(key: &Legend) -> GridButtonRow<Action> {
    GridButtonRow::new([(
        Action::Shortcuts,
        GridShortcut::assigned(
            i18n::text("key_center.settings"),
            key(Intent::Host(Action::Shortcuts)),
        )
        .button(),
    )])
}

/// 与普通设置按钮使用不同的助记键；渲染和输入共用该定义。
fn executable_buttons(key: &Legend) -> GridButtonRow<Action> {
    GridButtonRow::new([
        (
            Action::BrowseExecutable,
            GridShortcut::assigned(
                i18n::text("settings.executable_browse"),
                key(Intent::Host(Action::BrowseExecutable)),
            )
            .button(),
        ),
        (
            Action::DetectExecutable,
            GridShortcut::assigned(
                i18n::text("settings.executable_detect"),
                key(Intent::Host(Action::DetectExecutable)),
            )
            .button(),
        ),
    ])
}

/// Values required by one backend write, in the same order as the form.
pub(in crate::grid) type Changes = Vec<(String, Value)>;

/// Keep the open-time configuration immutable, independently of later successful applications.
struct Form {
    page: Page,
    draft: State<Vec<Value>>,
    applied: State<Vec<Value>>,
    dirty: Computed<Dirty>,
    /// An explicit project override can take the same effective value as its original inheritance.
    storage_changes: HashSet<String>,
}

#[derive(PartialEq)]
struct Dirty {
    rows: Vec<bool>,
    count: usize,
}

impl Form {
    fn new(page: Page) -> Self {
        let draft: Vec<_> = page
            .fields
            .iter()
            .map(|field| field.value.clone())
            .collect();
        Self {
            applied: State::new(draft.clone()),
            draft: State::new(draft),
            dirty: Computed::default(),
            page,
            storage_changes: HashSet::new(),
        }
    }

    /// Pure dependency tracking reuses per-field flags on navigation, scrolling and theme changes.
    fn dirty(&self) -> std::sync::Arc<Dirty> {
        self.dirty
            .get(|read| {
                let rows: Vec<_> = read
                    .state(&self.draft)
                    .iter()
                    .zip(read.state(&self.applied))
                    .map(|(a, b)| a != b)
                    .collect();
                let count = rows.iter().filter(|dirty| **dirty).count();
                Ok(Dirty { rows, count })
            })
            .expect("acyclic settings projection")
    }

    /// Compare against successful writes, so cancel can undo changes made by an earlier Apply.
    fn changes(&self, action: Action) -> Changes {
        self.page
            .fields
            .iter()
            .enumerate()
            .filter_map(|(index, field)| {
                let target = if action == Action::Cancel {
                    &field.value
                } else {
                    &self.draft[index]
                };
                if matches!(field.kind, Kind::Info) {
                    return None;
                }
                (target != &self.applied[index]
                    || (action == Action::Cancel && self.storage_changes.contains(&field.id)))
                .then(|| (field.id.clone(), target.clone()))
            })
            .collect()
    }

    /// Update Reset's inherited target and refresh its displayed value only for a clean page.
    fn refresh_default(&mut self, field_id: &str, value: Value, refresh_value: bool) -> bool {
        let Some(index) = self
            .page
            .fields
            .iter()
            .position(|field| field.id == field_id)
        else {
            return false;
        };
        self.page.fields[index].default = value.clone();
        if !refresh_value || *self.draft != *self.applied {
            return false;
        }
        batch(|| {
            self.draft.edit().expect("settings write")[index] = value.clone();
            self.applied.edit().expect("settings write")[index] = value;
        })
        .expect("settings input outside derivation");
        true
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Pane {
    Tree,
    Form,
}

/// Transient changes in a dropdown or text editor are committed to the form only on completion.
enum Editor {
    Input { text: String, field: GridTextField },
    Code { text: String, field: GridTextField },
    List { cursor: usize, value: Value },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::grid) enum Button {
    Cancel,
    Reset,
    Restore,
    Apply,
    Confirm,
}

pub(in crate::grid) const BUTTONS: [(Button, &str); 5] = [
    (Button::Cancel, "settings.cancel"),
    (Button::Reset, "settings.reset"),
    (Button::Restore, "settings.restore"),
    (Button::Apply, "settings.apply"),
    (Button::Confirm, "settings.confirm"),
];

fn buttons(key: &Legend) -> GridButtonRow<Button> {
    GridButtonRow::new(BUTTONS.into_iter().map(|(button, label)| {
        (
            button,
            GridShortcut::assigned(i18n::text(label), key(Intent::Button(button))).button(),
        )
    }))
}

/// A stable directory node. Parent links keep the hierarchy independent of backend page order.
struct Node {
    path: Vec<String>,
    parent: Option<usize>,
    page: Option<usize>,
    branch: bool,
}

impl Node {
    /// Build shared rows from stable node indices, including asynchronously appended pages.
    fn visible_tree(nodes: &[Self], expanded: &HashSet<usize>) -> GridTree {
        GridTree::from_parents(
            nodes
                .iter()
                .enumerate()
                .map(|(id, node)| (node.parent, node.branch && expanded.contains(&id))),
        )
    }

    /// Add missing ancestors for a page without disturbing any existing node indices.
    fn add_page(nodes: &mut Vec<Self>, page: &Page, index: usize) {
        let mut parent = None;
        for depth in 1..=page.path.len() {
            let path = &page.path[..depth];
            let id = nodes
                .iter()
                .position(|node| node.path == path)
                .unwrap_or_else(|| {
                    nodes.push(Self {
                        path: path.to_vec(),
                        parent,
                        page: None,
                        branch: false,
                    });
                    nodes.len() - 1
                });
            if depth == page.path.len() {
                nodes[id].page = Some(index);
            } else {
                nodes[id].branch = true;
            }
            parent = Some(id);
        }
    }
}

/// Own the selected directory, controls, draft and the scroll positions of each viewport.
pub(in crate::grid) struct Settings {
    forms: Vec<Form>,
    nodes: Vec<Node>,
    expanded: HashSet<usize>,
    /// Shared visible order for painting, pointer hits, keyboard navigation and the caret.
    visible: GridTree,
    tree_row: usize,
    page: usize,
    row: usize,
    pane: Pane,
    editor: Option<Editor>,
    error: String,
    cleanup: Option<[String; 2]>,
    /// 最近一次成功的显式检查结果，与错误颜色分开呈现。
    notice: String,
    pub(in crate::grid) composition: Composition,
    split: view::Split,
    tree_scroll: GridView,
    form_scroll: GridView,
    selector_scroll: GridView,
    /// The code body moves independently of its fixed border and the surrounding form.
    code_scroll: GridView,
    wheel_remainder: [f32; 4],
    reveal: bool,
    panels: [Entity<Panel>; 7],
    form_chrome: Entity<Panel>,
    controls: crate::ui::update::ControlPublication<controls::Controls>,
}

impl Settings {
    /// Take the opening snapshot once, before any control can change an owner.
    pub(in crate::grid) fn new(mut pages: Vec<Page>, metrics: Metrics, cx: &mut App) -> Self {
        if pages.is_empty() {
            pages.push(Page {
                id: String::new(),
                path: vec![i18n::text("settings.title").into()],
                fields: vec![],
            });
        }
        let page = pages
            .iter()
            .position(|p| p.id == "core.vim.indent")
            .unwrap_or(0);
        let mut nodes = Vec::<Node>::new();
        for (index, page) in pages.iter().enumerate() {
            Node::add_page(&mut nodes, page, index);
        }
        let tree_row = nodes
            .iter()
            .position(|node| node.page == Some(page))
            .unwrap_or(0);
        let expanded = nodes
            .iter()
            .enumerate()
            .filter_map(|(id, node)| {
                (node.parent.is_none() || pages[page].path.starts_with(&node.path)).then_some(id)
            })
            .collect();
        Self {
            forms: pages.into_iter().map(Form::new).collect(),
            visible: Node::visible_tree(&nodes, &expanded),
            nodes,
            expanded,
            tree_row,
            page,
            row: 0,
            pane: Pane::Tree,
            editor: None,
            error: String::new(),
            cleanup: None,
            notice: String::new(),
            composition: Composition::default(),
            split: view::Split::default(),
            tree_scroll: GridView::default(),
            form_scroll: GridView::default(),
            selector_scroll: GridView::default(),
            code_scroll: GridView::default(),
            wheel_remainder: [0.; 4],
            reveal: true,
            panels: std::array::from_fn(|_| cx.new(|_| Panel::new(metrics))),
            form_chrome: cx.new(|_| Panel::new(metrics)),
            controls: Default::default(),
        }
    }

    pub(in crate::grid) fn pages(&self) -> impl Iterator<Item = &Page> {
        self.forms.iter().map(|form| &form.page)
    }

    /// Attach newly available backend pages without changing the open session's existing snapshots.
    pub(in crate::grid) fn append_pages(&mut self, pages: Vec<Page>) {
        let previous_len = self.nodes.len();
        for page in pages {
            if self.forms.iter().any(|form| form.page.id == page.id) {
                continue;
            }
            Node::add_page(&mut self.nodes, &page, self.forms.len());
            self.forms.push(Form::new(page));
        }
        if self.nodes.len() == previous_len {
            return;
        }
        self.expanded.extend(
            self.nodes
                .iter()
                .enumerate()
                .skip(previous_len)
                .filter_map(|(i, n)| n.parent.is_none().then_some(i)),
        );
        self.visible = Node::visible_tree(&self.nodes, &self.expanded);
    }

    pub(in crate::grid) fn has_draft(&self) -> bool {
        self.editor.is_some() || self.forms.iter().any(|form| form.dirty().count > 0)
    }

    /// Gather writes across every visited page or only the currently displayed one for Apply.
    pub(in crate::grid) fn plan(&self, action: Action) -> Vec<(Page, Changes)> {
        self.forms
            .iter()
            .enumerate()
            .filter(|(index, _)| action != Action::Apply || *index == self.page)
            .filter_map(|(_, form)| {
                let changes = form.changes(action);
                (!changes.is_empty()).then(|| (form.page.clone(), changes))
            })
            .collect()
    }

    /// Snapshot the successful values of a single write for compensating earlier page writes.
    pub(in crate::grid) fn applied_changes(
        &self,
        id: &str,
        changes: &[(String, Value)],
    ) -> Changes {
        let Some(form) = self.forms.iter().find(|form| form.page.id == id) else {
            return vec![];
        };
        changes
            .iter()
            .filter_map(|(key, _)| {
                let index = form.page.fields.iter().position(|field| field.id == *key)?;
                Some((key.clone(), form.applied[index].clone()))
            })
            .collect()
    }

    /// Record values only after their owner confirms the write.
    pub(in crate::grid) fn mark_written(&mut self, id: &str, changes: &[(String, Value)]) {
        let Some(form) = self.forms.iter_mut().find(|form| form.page.id == id) else {
            return;
        };
        for (key, value) in changes {
            if let Some(index) = form.page.fields.iter().position(|field| field.id == *key) {
                form.applied.edit().expect("settings write")[index] = value.clone();
            }
        }
    }

    /// Reflect a newly inherited value in clean rows, retaining independent drafts and the
    /// original Cancel baseline. Text currently being typed lives in a separate transient editor.
    pub(in crate::grid) fn refresh_inherited_value(
        &mut self,
        page_id: &str,
        field_id: &str,
        value: Value,
    ) {
        let Some(form) = self.forms.iter_mut().find(|form| form.page.id == page_id) else {
            return;
        };
        let Some(index) = form
            .page
            .fields
            .iter()
            .position(|field| field.id == field_id)
        else {
            return;
        };
        if form.draft[index] == form.applied[index] {
            form.draft.edit().expect("settings write")[index] = value.clone();
        }
        form.applied.edit().expect("settings write")[index] = value;
    }

    /// Refresh a parent's inherited default while preserving drafts, active editing and Cancel history.
    pub(in crate::grid) fn refresh_inherited_default(
        &mut self,
        page_id: &str,
        field_id: &str,
        value: Value,
        refresh_value: bool,
    ) -> bool {
        let Some(index) = self.forms.iter().position(|form| form.page.id == page_id) else {
            return false;
        };
        let editing = self.page == index && self.editor.is_some();
        self.forms[index].refresh_default(field_id, value, refresh_value && !editing)
    }

    /// Refresh inherited controls after applying a parent style, preserving independent drafts and Cancel history.
    pub(in crate::grid) fn refresh_highlight_pages(&mut self, pages: Vec<Page>) {
        for page in pages {
            let Some(form) = self.forms.iter_mut().find(|f| f.page.id == page.id) else {
                continue;
            };
            for (i, (current, field)) in form.page.fields.iter_mut().zip(page.fields).enumerate() {
                debug_assert_eq!(current.id, field.id);
                if form.draft[i] == form.applied[i] {
                    form.draft.edit().expect("settings write")[i] = field.value.clone();
                }
                form.applied.edit().expect("settings write")[i] = field.value;
                current.default = field.default;
                current.kind = field.kind;
            }
        }
    }

    /// Include a changed override representation in Cancel even if effective values compare equal.
    pub(in crate::grid) fn mark_storage_changed(
        &mut self,
        page_id: &str,
        field_id: &str,
        changed: bool,
    ) {
        if let Some(form) = self.forms.iter_mut().find(|form| form.page.id == page_id) {
            if changed {
                form.storage_changes.insert(field_id.to_owned());
            } else {
                form.storage_changes.remove(field_id);
            }
        }
    }

    /// Rebind captions after applying a language change, retaining edits and the open-time snapshot.
    pub(in crate::grid) fn relabel(&mut self, pages: Vec<Page>) {
        for node in &mut self.nodes {
            if let Some(page) = self
                .forms
                .iter()
                .find(|form| form.page.path.starts_with(&node.path))
                && let Some(translated) = pages.iter().find(|p| p.id == page.page.id)
                && translated.path.len() >= node.path.len()
            {
                node.path = translated.path[..node.path.len()].to_vec();
            }
        }
        for form in &mut self.forms {
            if let Some(translated) = pages.iter().find(|p| p.id == form.page.id) {
                form.page.path.clone_from(&translated.path);
                for field in &mut form.page.fields {
                    if let Some(other) = translated.fields.iter().find(|f| f.id == field.id) {
                        field.kind.clone_from(&other.kind);
                        field.label.clone_from(&other.label);
                        if matches!(field.kind, Kind::Info) {
                            field.value.clone_from(&other.value);
                            field.default.clone_from(&other.default);
                        }
                    }
                }
            }
        }
    }

    /// Rebase clean controls after another settings owner writes. Retain the user's edits.
    pub(in crate::grid) fn refresh_saved_page(&mut self, page: Page) {
        if let Some(form) = self.forms.iter_mut().find(|f| f.page.id == page.id) {
            let edits = form.changes(Action::Apply);
            *form = Form::new(page);
            for (key, value) in edits {
                if let Some(index) = form.page.fields.iter().position(|field| field.id == key) {
                    form.draft.edit().expect("settings write")[index] = value;
                }
            }
        }
    }

    /// Confirmed irreversible writes become the new baseline even if the user cancels later edits.
    pub(in crate::grid) fn replace_saved_page(&mut self, page: Page) {
        if let Some(form) = self.forms.iter_mut().find(|f| f.page.id == page.id) {
            *form = Form::new(page);
        }
    }

    pub(in crate::grid) fn set_error(&mut self, error: String) {
        self.error = error;
        self.notice.clear();
    }

    /// 捕获当前程序字段；只有表单命令模式可以发起原生操作。
    pub(in crate::grid) fn executable_field(&self) -> Option<ExecutableField> {
        if self.pane != Pane::Form || self.editor.is_some() {
            return None;
        }
        let field = self.field()?;
        let Kind::Executable(declaration) = &field.kind else {
            return None;
        };
        Some(ExecutableField {
            page: self.forms[self.page].page.id.clone(),
            id: field.id.clone(),
            declaration: declaration.clone(),
            path: self.forms[self.page].draft[self.row]
                .as_str()
                .unwrap_or_default()
                .to_owned(),
        })
    }

    /// 验证成功只更新原字段的草稿；持久化仍由 Apply/Confirm 所有。
    pub(in crate::grid) fn set_executable_draft(
        &mut self,
        field: &ExecutableField,
        path: String,
        version: String,
    ) {
        let Some(form) = self
            .forms
            .iter_mut()
            .find(|form| form.page.id == field.page)
        else {
            return;
        };
        let Some(index) = form
            .page
            .fields
            .iter()
            .position(|item| item.id == field.id && matches!(item.kind, Kind::Executable(_)))
        else {
            return;
        };
        form.draft.edit().expect("settings write")[index] = Value::String(path);
        self.error.clear();
        self.notice = version;
        self.reveal = true;
    }

    #[cfg(all(test, windows))]
    pub(in crate::grid) fn selected_tree_path(&self) -> &[String] {
        &self.nodes[self.tree_row].path
    }

    #[cfg(all(test, windows))]
    pub(in crate::grid) fn selected_page_id(&self) -> &str {
        &self.forms[self.page].page.id
    }

    #[cfg(all(test, windows))]
    pub(in crate::grid) fn selected_field_id(&self) -> Option<&str> {
        self.field().map(|field| field.id.as_str())
    }

    /// Change the expansion state and reindex visible rows together.
    fn set_expanded(&mut self, id: usize, open: bool) -> bool {
        let changed = if open {
            self.expanded.insert(id)
        } else {
            self.expanded.remove(&id)
        };
        if changed {
            self.visible = Node::visible_tree(&self.nodes, &self.expanded);
        }
        changed
    }

    fn field(&self) -> Option<&Field> {
        self.forms[self.page].page.fields.get(self.row)
    }

    fn clear_editor(&mut self) {
        self.editor = None;
        self.selector_scroll = GridView::default();
        self.wheel_remainder[2] = 0.;
        self.composition.clear();
        self.error.clear();
        self.notice.clear();
    }
}

#[cfg(test)]
mod inheritance_tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn inherited_rule_template_refresh_preserves_drafts_and_cancel_snapshot() {
        let mut form = Form::new(Page {
            id: "rules.project.language".into(),
            path: vec!["Rules".into()],
            fields: vec![
                Field {
                    id: "mode".into(),
                    label: "Mode".into(),
                    kind: Kind::Text,
                    value: json!("inherit"),
                    default: json!("inherit"),
                },
                Field {
                    id: "script".into(),
                    label: "JavaScript".into(),
                    kind: Kind::Code,
                    value: json!("return true;"),
                    default: json!("return true;"),
                },
            ],
        });
        assert!(form.refresh_default("script", json!("return false;"), true));
        assert_eq!(form.draft[1], json!("return false;"));
        assert_eq!(form.applied[1], json!("return false;"));
        assert_eq!(form.page.fields[1].value, json!("return true;"));
        assert!(form.changes(Action::Apply).is_empty());
        assert_eq!(
            form.changes(Action::Cancel),
            vec![("script".into(), json!("return true;"))]
        );

        // Selecting a custom mode already pins the displayed code, even before editing its text.
        form.draft.edit().expect("settings write")[0] = json!("script");
        assert!(!form.refresh_default("script", json!("return nb.exists('x');"), true));
        assert_eq!(form.draft[1], json!("return false;"));
        assert_eq!(form.applied[1], json!("return false;"));
        assert_eq!(form.page.fields[1].default, json!("return nb.exists('x');"));
        form.draft.edit().expect("settings write")[1] = json!("// user draft\nreturn true;");
        assert!(!form.refresh_default("script", json!("return true;"), true));
        assert_eq!(form.draft[1], json!("// user draft\nreturn true;"));
        assert_eq!(form.page.fields[1].value, json!("return true;"));
    }
}
