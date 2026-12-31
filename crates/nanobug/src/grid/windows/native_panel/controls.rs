//! Only retained declarations can provide an action and its payload.
use super::*;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::grid) enum ControlKind {
    Binding(usize),
    Button(usize),
    Menu,
    Append,
    Ignore,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::grid) struct Control {
    pub kind: ControlKind,
    pub pane: String,
    pub action: String,
    pub keys: Vec<String>,
    pub label: String,
    pub title: Option<String>,
}

pub(super) fn letters(key: &str) -> Vec<String> {
    if key.len() == 1 && key.as_bytes()[0].is_ascii_alphabetic() {
        vec![key.to_ascii_lowercase(), key.to_ascii_uppercase()]
    } else if key.is_empty() {
        vec![]
    } else {
        vec![key.to_owned()]
    }
}

impl NativePanel {
    pub(in crate::grid) fn controls(&self) -> Vec<Control> {
        if self.menu_open() {
            return self.menu_controls();
        }
        let Some(pane) = self.frame.panes.iter().find(|p| p.id == self.focus) else {
            return vec![];
        };
        let mut controls = vec![];
        if let Content::Buttons { items } = &pane.content {
            for (index, item) in items.iter().enumerate().filter(|(_, item)| !item.disabled) {
                let key = GridShortcut::localized_button(&item.label);
                controls.push(Control {
                    kind: ControlKind::Button(index),
                    pane: pane.id.clone(),
                    action: item.action.clone(),
                    keys: letters(key.legend()),
                    label: item.label.clone(),
                    title: None,
                });
            }
        }
        let titles: Vec<_> = self
            .frame
            .panes
            .iter()
            .filter_map(|target| title_shortcut(target).map(|(_, declared)| (target, declared)))
            .collect();
        for (index, binding) in pane.bindings.iter().enumerate() {
            if matches!(
                binding.key.as_str(),
                "Checkbox" | "Click" | "DoubleClick" | "ContextMenu"
            ) {
                continue;
            }
            let title = titles
                .iter()
                .find_map(|(target, declared)| (*declared == binding).then_some(*target));
            let keys = if title.is_some() {
                letters(&binding.key)
                    .into_iter()
                    .filter(|key| {
                        *key == binding.key || !pane.bindings.iter().any(|other| other.key == *key)
                    })
                    .collect()
            } else {
                vec![binding.key.clone()]
            };
            controls.push(Control {
                kind: if binding.action == "@comparison-append" {
                    ControlKind::Append
                } else if binding.action == "@ignore" {
                    ControlKind::Ignore
                } else {
                    ControlKind::Binding(index)
                },
                pane: pane.id.clone(),
                action: binding.action.clone(),
                keys,
                title: title.map(|p| p.id.clone()),
                label: title.map_or_else(|| binding.action.clone(), |pane| pane.title.clone()),
            });
        }
        controls
    }

    /// A keyboard shortcut for a grouped row menu needs the same live row as a right click.
    pub(in crate::grid) fn control_target_enabled(&self, control: &Control) -> bool {
        if self.menu_open() || control.pane != self.focus {
            return false;
        }
        if !matches!(control.kind, ControlKind::Binding(_))
            || control.title.is_some()
            || !self.has_selection_group()
            || !self.context_action(&control.action)
        {
            return true;
        }
        self.focused_list_row()
            .is_some_and(|id| self.has_list_row(&control.pane, id))
    }

    pub(in crate::grid) fn activate_control(&mut self, control: &Control) -> Option<Vec<Effect>> {
        if control.kind == ControlKind::Menu {
            return self.activate_menu_entry(control);
        }
        if !self.control_target_enabled(control) {
            return None;
        }
        self.list_press = None;
        let pane = self
            .frame
            .panes
            .iter()
            .find(|pane| pane.id == control.pane)?;
        let payload = match control.kind {
            ControlKind::Ignore | ControlKind::Menu | ControlKind::Append => return None,
            ControlKind::Button(index) => {
                let Content::Buttons { items } = &pane.content else {
                    return None;
                };
                let item = items
                    .get(index)
                    .filter(|item| !item.disabled && item.action == control.action)?;
                item.argument.clone()
            }
            ControlKind::Binding(index) => {
                let binding = pane
                    .bindings
                    .get(index)
                    .filter(|binding| binding.action == control.action)?;
                if let Some(target) = self.frame.panes.iter().find(|target| {
                    title_shortcut(target).is_some_and(|(_, declared)| declared == binding)
                }) {
                    if self
                        .areas
                        .get(&target.id)
                        .is_some_and(|area| area.w > 0 && area.h > 0)
                    {
                        return Some(self.focus_pane(target.id.clone()));
                    }
                    self.local_focus = None;
                }
                binding.argument.clone()
            }
        };
        Some(vec![Effect::Action {
            pane: pane.id.clone(),
            action: control.action.clone(),
            argument: self.argument(&control.action, payload),
        }])
    }

    pub(in crate::grid) fn dismiss_panel(&self) -> Vec<Effect> {
        let include_text = !self.frame.panes.iter().any(|pane| {
            pane.id == self.focus
                && matches!(&pane.content, Content::Text {document} if document.read_only)
        });
        self.frame
            .on_escape
            .as_ref()
            .map(|action| {
                vec![Effect::Action {
                    pane: "@panel".into(),
                    action: action.clone(),
                    argument: self.callback_argument(
                        Value::Null,
                        include_text && !self.frame.metadata_actions.contains(action),
                    ),
                }]
            })
            .unwrap_or_else(|| vec![Effect::Close])
    }
}
