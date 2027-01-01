//! Native adapter for fixed-target public menus; no Git behavior lives here.

use super::*;

/// Context menus may open web pages, never file URLs, credentials, or executable URI handlers.
fn valid_web_url(value: &str) -> Option<String> {
    if value.len() > 8192 {
        return None;
    }
    let url = url::Url::parse(value).ok()?;
    (matches!(url.scheme(), "https" | "http")
        && url.host_str().is_some()
        && url.username().is_empty()
        && url.password().is_none())
    .then(|| url.to_string())
}

use crate::ui::components::grid_menu::{GridMenu, HoverTicket};
use nanobug_plugin_sdk::panel::{
    ContextMenu, ContextMenuEntry, MenuAnchor, MenuKind, MenuLevel, MenuTree,
};
use std::time::Instant;

pub(in crate::grid) enum MenuStep {
    Move(isize),
    Page(bool),
    Expand,
    Collapse,
    Cancel,
    Activate,
}

impl NativePanel {
    pub(in crate::grid) fn menu_level(&self) -> Option<(u64, &str)> {
        if !self.context_open() {
            return None;
        }
        Some((
            self.context_definition.as_ref()?.id,
            self.context_menu.as_ref()?.active_level(),
        ))
    }

    pub(in crate::grid) fn menu_action(&self, id: &str) -> Option<&str> {
        let (_, level) = self.menu_level()?;
        let menu = self.context_definition.as_ref()?.tree.levels.get(level)?;
        let entry = menu
            .items
            .iter()
            .find(|entry| entry.id == id && entry.selectable())?;
        let MenuKind::Action { action, .. } = &entry.kind else {
            return None;
        };
        Some(action)
    }

    pub(super) fn menu_controls(&self) -> Vec<Control> {
        let (Some(definition), Some(component)) = (&self.context_definition, &self.context_menu)
        else {
            return vec![];
        };
        let Some(level) = definition.tree.levels.get(component.active_level()) else {
            return vec![];
        };
        level
            .items
            .iter()
            .filter(|entry| entry.selectable())
            .map(|entry| Control {
                kind: ControlKind::Menu,
                pane: component.active_level().to_owned(),
                action: entry.id.clone(),
                keys: entry
                    .mnemonic
                    .filter(|key| {
                        level
                            .items
                            .iter()
                            .filter(|candidate| {
                                candidate.selectable()
                                    && candidate
                                        .mnemonic
                                        .is_some_and(|other| other.eq_ignore_ascii_case(key))
                            })
                            .count()
                            == 1
                    })
                    .map(|key| controls::letters(&key.to_string()))
                    .unwrap_or_default(),
                label: entry.label.clone(),
                title: None,
            })
            .collect()
    }

    pub(super) fn activate_menu_entry(&mut self, entry: &Control) -> Option<Vec<Effect>> {
        if !self.context_open() {
            return None;
        }
        let component = self.context_menu.as_mut()?;
        if component.active_level() != entry.pane || !component.select_entry(&entry.action) {
            return None;
        }
        Some(self.activate_context_menu())
    }

    /// Keep the displayed shortcut and the selection in the very same menu used for hit tests.
    pub(in crate::grid) fn set_assigned_keys(&mut self, keys: BTreeMap<String, Option<String>>) {
        if self.assigned_keys == keys {
            return;
        }
        self.assigned_keys = keys;
        if let Some(menu) = &self.context_definition
            && let Some(component) = &mut self.context_menu
        {
            let tree = assigned_tree(menu.tree.clone(), &self.assigned_keys);
            if let Err(error) = component.update(tree) {
                self.set_error(error);
            }
        }
    }

    /// Keep a dismissed instance retired until the publisher explicitly opens another one.
    pub(super) fn sync_context_menu(&mut self, next: &Panel) {
        let definition = next.context_menu.clone().or_else(|| {
            next.menu.as_ref().map(|menu| {
                if !self.context_legacy
                    || self.frame.menu.as_ref() != Some(menu)
                    || self.context_definition.is_none()
                {
                    self.context_sequence = self.context_sequence.wrapping_add(1).max(1);
                }
                let source = next
                    .focus
                    .as_ref()
                    .filter(|id| next.panes.iter().any(|pane| &pane.id == *id))
                    .cloned()
                    .unwrap_or_else(|| self.focus.clone());
                let row = self
                    .panes
                    .get(&source)
                    .and_then(|state| state.selected.clone())
                    .unwrap_or_default();
                let items = menu
                    .items
                    .iter()
                    .enumerate()
                    .map(|(index, item)| {
                        let (label, mnemonic) = GridShortcut::menu_parts(&item.label);
                        ContextMenuEntry {
                            id: format!("legacy:{index}:{}", item.action),
                            label,
                            kind: MenuKind::Action {
                                action: item.action.clone(),
                                argument: item.argument.clone(),
                            },
                            enabled: !item.disabled,
                            disabled_reason: None,
                            icon: None,
                            shortcut: None,
                            mnemonic,
                            tooltip: None,
                        }
                    })
                    .collect();
                ContextMenu {
                    id: self.context_sequence,
                    source,
                    target: Value::Null,
                    anchor: MenuAnchor::Selection { row },
                    tree: MenuTree {
                        root: "legacy".into(),
                        levels: BTreeMap::from([(
                            "legacy".into(),
                            MenuLevel {
                                title: menu.title.clone(),
                                items,
                            },
                        )]),
                    },
                    on_close: menu.on_close.clone(),
                }
            })
        });
        let Some(menu) = definition.as_ref().filter(|_| !next.closed) else {
            self.context_menu = None;
            self.context_definition = None;
            self.context_hover = None;
            return;
        };
        let legacy = next.context_menu.is_none();
        let same = self.context_legacy == legacy
            && self.context_definition.as_ref().is_some_and(|old| {
                old.id == menu.id && old.source == menu.source && old.target == menu.target
            });
        if same && self.context_dismissed == Some(menu.id) {
            return;
        }
        let tree = assigned_tree(menu.tree.clone(), &self.assigned_keys);
        let result = if same && let Some(component) = &mut self.context_menu {
            component.update(tree)
        } else {
            self.context_hover = None;
            GridMenu::new(tree, (0, 0), String::new()).map(|component| {
                self.context_menu = Some(component);
                self.context_dismissed = None;
            })
        };
        if let Err(error) = result {
            self.set_error(error);
            self.context_menu = None;
        }
        self.context_legacy = legacy;
        self.context_definition = definition;
    }

    pub(in crate::grid) fn context_open(&self) -> bool {
        self.context_definition.as_ref().is_some_and(|menu| {
            self.context_dismissed != Some(menu.id) && self.context_menu.is_some()
        })
    }

    /// Bound menus to the panel's full content allocation, excluding tabs and key hints.
    pub(super) fn context_viewport(&self) -> Rect {
        let x = self.areas.values().map(|area| area.x).min().unwrap_or(0);
        let y = self.areas.values().map(|area| area.y).min().unwrap_or(0);
        let right = self
            .areas
            .values()
            .map(|area| area.x + area.w)
            .max()
            .unwrap_or(x);
        let bottom = self
            .areas
            .values()
            .map(|area| area.y + area.h)
            .max()
            .unwrap_or(y);
        Rect {
            x,
            y,
            w: right.saturating_sub(x),
            h: bottom.saturating_sub(y),
        }
    }

    /// Follow the originating row across layout changes, without changing its frozen target.
    pub(super) fn anchor_context_menu(&mut self) {
        let Some(menu) = &self.context_definition else {
            return;
        };
        let anchor = match &menu.anchor {
            MenuAnchor::Pointer { column, row } => (*column, *row),
            MenuAnchor::Selection { row } => {
                let area = self
                    .body_area(&menu.source)
                    .unwrap_or_else(|| self.context_viewport());
                let index = self
                    .panes
                    .get(&menu.source)
                    .and_then(|state| state.row_indices.get(row))
                    .copied()
                    .unwrap_or(0);
                let first = self
                    .panes
                    .get(&menu.source)
                    .map_or(0, |state| state.scroll.y().first_cell());
                (
                    area.x + 2,
                    area.y + index.saturating_sub(first).min(area.h.saturating_sub(1)),
                )
            }
        };
        if let Some(component) = &mut self.context_menu {
            component.set_anchor(anchor);
        }
    }

    /// Restore source focus locally before dispatching the optional bounded close callback.
    fn dismiss_context_menu(&mut self) -> Vec<Effect> {
        let Some(menu) = &self.context_definition else {
            return Vec::new();
        };
        self.context_dismissed = Some(menu.id);
        self.context_hover = None;
        self.focus.clone_from(&menu.source);
        self.local_focus = Some(menu.source.clone());
        menu.on_close
            .as_ref()
            .map(|action| {
                vec![Effect::Action {
                    pane: "@menu".into(),
                    action: action.clone(),
                    argument: if self.context_legacy {
                        Value::Null
                    } else {
                        menu.action_argument(&Value::Null, None)
                    },
                }]
            })
            .unwrap_or_default()
    }

    fn activate_context_menu(&mut self) -> Vec<Effect> {
        let Some(component) = &mut self.context_menu else {
            return Vec::new();
        };
        if component.open_submenu() {
            return Vec::new();
        }
        let Some(entry) = component.selected().cloned() else {
            return Vec::new();
        };
        let MenuKind::Action { action, argument } = &entry.kind else {
            return Vec::new();
        };
        let Some(menu) = &self.context_definition else {
            return Vec::new();
        };
        let payload = if self.context_legacy {
            self.argument(action, argument.clone())
        } else {
            menu.action_argument(argument, Some(&entry.id))
        };
        if action == "@clipboard" {
            let mut effects = argument
                .get("text")
                .and_then(Value::as_str)
                .map(|text| vec![Effect::Clipboard(text.into())])
                .unwrap_or_default();
            effects.extend(self.dismiss_context_menu());
            return effects;
        }
        if action == "@open-url" {
            let mut effects = argument
                .get("url")
                .and_then(Value::as_str)
                .and_then(valid_web_url)
                .map(|url| vec![Effect::OpenUrl(url)])
                .unwrap_or_default();
            effects.extend(self.dismiss_context_menu());
            return effects;
        }
        self.context_dismissed = Some(menu.id);
        self.context_hover = None;
        // An action closes the popup immediately. Keep the next native key attached to its
        // source pane while the asynchronous guest response is still being processed.
        self.focus.clone_from(&menu.source);
        self.local_focus = Some(menu.source.clone());
        vec![Effect::Action {
            pane: "@menu".into(),
            action: action.clone(),
            argument: payload,
        }]
    }

    pub(in crate::grid) fn step_context_menu(
        &mut self,
        step: MenuStep,
        spacing: &TextSpacing,
        now: f64,
    ) -> Vec<Effect> {
        if !self.context_open() {
            return Vec::new();
        }
        let viewport = self.context_viewport();
        let menu = self.context_menu.as_mut().unwrap();
        match step {
            MenuStep::Move(delta) => {
                self.step_menu(ListStep::Relative(delta), spacing, now);
                return vec![];
            }
            MenuStep::Page(down) => {
                self.step_menu(ListStep::Page(down), spacing, now);
                return vec![];
            }
            MenuStep::Expand => {
                menu.open_submenu();
            }
            MenuStep::Collapse => {
                menu.back();
            }
            MenuStep::Cancel => {
                if !menu.back() {
                    return self.dismiss_context_menu();
                }
            }
            MenuStep::Activate => return self.activate_context_menu(),
        }
        self.context_menu
            .as_mut()
            .unwrap()
            .advance(ScrollInput::Reveal, viewport, spacing, now);
        Vec::new()
    }

    pub(super) fn context_press(
        &mut self,
        position: Point<Pixels>,
        metrics: Metrics,
        spacing: &TextSpacing,
    ) -> Vec<Effect> {
        let viewport = self.context_viewport();
        let menu = self.context_menu.as_mut().unwrap();
        if menu.select_point(position, viewport, spacing, metrics) {
            return self.activate_context_menu();
        }
        if !menu.contains(position, viewport, spacing, metrics) {
            return self.dismiss_context_menu();
        }
        Vec::new()
    }

    pub(in crate::grid) fn context_hover(
        &mut self,
        position: Point<Pixels>,
        metrics: Metrics,
        spacing: &TextSpacing,
    ) -> Option<HoverTicket> {
        let viewport = self.context_viewport();
        self.context_menu
            .as_mut()?
            .hover(position, viewport, spacing, metrics, Instant::now())
    }

    pub(in crate::grid) fn finish_context_hover(&mut self, ticket: HoverTicket) -> bool {
        self.context_open()
            && self
                .context_menu
                .as_mut()
                .unwrap()
                .finish_hover(ticket, Instant::now())
    }

    pub(in crate::grid) fn retain_context_hover(&mut self, task: gpui::Task<()>) {
        self.context_hover = Some(task);
    }

    /// Right-click selects without toggling trees, entering history or queuing a preview read.
    pub(in crate::grid) fn context_request(
        &mut self,
        position: Point<Pixels>,
        metrics: Metrics,
    ) -> Vec<Effect> {
        if self.context_open() {
            return self.dismiss_context_menu();
        }
        let (x, y) = metrics.cell(position);
        let Some(id) = self.pane_at(x, y) else {
            return Vec::new();
        };
        let Some(_) = self.body_area(&id).filter(|body| body.contains(x, y)) else {
            return Vec::new();
        };
        let Some(pane) = self.frame.panes.iter().find(|pane| pane.id == id) else {
            return Vec::new();
        };
        let Some(binding) = pane
            .bindings
            .iter()
            .find(|binding| binding.key == "ContextMenu")
        else {
            return Vec::new();
        };
        let binding = binding.clone();
        if matches!(&pane.content, Content::List { .. }) {
            let Some(row) = self.list_row_at(&id, position, metrics) else {
                return Vec::new();
            };
            self.context_select_member(&id, &row);
            self.panes.get_mut(&id).unwrap().selected = Some(row);
        }
        self.focus = id.clone();
        self.local_focus = Some(id.clone());
        self.list_press = None;
        let mut argument = self.callback_argument(binding.argument, false);
        self.attach_selection(&mut argument);
        argument["menu_anchor"] = json!({"type":"pointer","column":x,"row":y});
        vec![Effect::Action {
            pane: id,
            action: binding.action,
            argument,
        }]
    }
}

fn assigned_tree(mut tree: MenuTree, assigned: &BTreeMap<String, Option<String>>) -> MenuTree {
    for item in tree.levels.values_mut().flat_map(|level| &mut level.items) {
        let Some(key) = assigned.get(&item.id).or_else(|| match &item.kind {
            MenuKind::Action { action, .. } => assigned.get(action),
            _ => None,
        }) else {
            continue;
        };
        if let Some(letter) = item.mnemonic {
            if key
                .as_deref()
                .is_some_and(|key| key.eq_ignore_ascii_case(&letter.to_string()))
            {
                continue;
            }
            item.label = item.label.replace(&format!("({letter})"), "");
            item.mnemonic = None;
        }
        if key.is_some() || item.shortcut.is_none() {
            item.shortcut = key.clone();
        }
    }
    tree
}

#[cfg(test)]
mod web_url_tests {
    use super::valid_web_url;
    #[test]
    fn menu_web_links_reject_native_handlers_and_credentials() {
        assert!(valid_web_url("https://github.com/a/b/commit/abc").is_some());
        for value in [
            "file:///C:/secret",
            "javascript:alert(1)",
            "ms-settings:privacy",
            "https://u:p@github.com/a/b",
        ] {
            assert!(valid_web_url(value).is_none());
        }
    }
}
