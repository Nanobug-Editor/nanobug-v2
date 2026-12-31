//! Publish only the focused pane's actual controls. No caller can supply a callback payload.
use super::Workspace;
use crate::grid::windows::native_panel::{Control, ControlKind};
use nanobug::{
    commands::{Definition, Execution, Failure, NoArgs, OriginKind, Risk, TargetKind},
    plugins::session::Key,
    shortcuts::bindings::{Binding, Keymap, Layer},
};
use std::{collections::BTreeMap, sync::Arc};

const ORIGIN: &str = "native-panel";

#[derive(PartialEq)]
struct Owner {
    project: u64,
    generation: u64,
    key: Option<Key>,
    panel: String,
    pane: String,
}

impl Owner {
    fn prefix(&self) -> String {
        let source = match &self.key {
            Some(key) => format!("{}.{}", key.namespace, segment(&key.instance.module)),
            None => String::from("conflict"),
        };
        format!(
            "panel.control.{source}.{}.{}",
            segment(&self.panel),
            segment(&self.pane)
        )
    }
}

struct Stamp {
    surface: u64,
    panel: u64,
    menu: Option<(u64, String)>,
}

#[derive(Default)]
pub(in crate::grid::workspace::plugins) struct Controls {
    owner: Option<Owner>,
    stamp: Option<Stamp>,
    target: Option<Arc<str>>,
    pub(super) press: Option<super::Press>,
    pub(super) clicked: Option<crate::grid::windows::native_panel::Hunk>,
    fold: Option<String>,
    declarations: Vec<Control>,
    registered: BTreeMap<String, Control>,
    assignments: Vec<Binding>,
}

pub(in crate::grid::workspace::plugins) fn segment(text: &str) -> String {
    if !text.is_empty() && text.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-') {
        return text.to_owned();
    }
    let mut escaped = String::from("_");
    for byte in text.bytes() {
        use std::fmt::Write;
        write!(escaped, "{byte:02x}").unwrap();
    }
    escaped
}

impl Workspace {
    /// A failed worker cannot acknowledge its own metadata-only close action.
    pub(super) fn retained_close(&self, id: &str) -> bool {
        self.plugins
            .panel_controls
            .registered
            .get(id)
            .is_some_and(|control| {
                control.action == "close"
                    && matches!(
                        control.kind,
                        ControlKind::Binding(_) | ControlKind::Button(_)
                    )
            })
            && self.plugins.surface.native().is_some_and(|panel| {
                panel
                    .frame()
                    .metadata_actions
                    .iter()
                    .any(|action| action == "close")
            })
    }

    pub(in crate::grid::workspace) fn panel_shortcut_target(&self) -> Option<Arc<str>> {
        self.plugins
            .panel_controls
            .target
            .clone()
            .or_else(|| self.native_overlay().map(|p| p.frame().id.as_str().into()))
    }

    pub(in crate::grid::workspace) fn sync_panel_controls(&mut self) {
        let state = self.native_overlay().and_then(|panel| {
            let project = self.projects.active_project()?.plugin_scope;
            let (generation, revision, key) = if self.file_changes.conflict.is_some() {
                (0, 0, None)
            } else if self.file_history.window.is_some() {
                return None;
            } else {
                let key = self.plugins.surface.key.as_ref()?;
                if project != key.instance.project {
                    return None;
                }
                let frame = self.plugins.surface.accepted_surface()?;
                (frame.generation, frame.revision, Some(key))
            };
            Some((project, generation, revision, key, panel))
        });
        let previous = &self.plugins.panel_controls;
        let (owner, stamp, declarations, fold) = match state {
            Some((project, generation, surface, key, panel)) => {
                let fold = panel.fold_shortcut();
                let menu = panel.menu_level();
                // This runs on repaint too. Compare borrowed identities before encoding any IDs.
                let same_owner = previous.owner.as_ref().is_some_and(|owner| {
                    owner.project == project
                        && owner.generation == generation
                        && owner.key.as_ref() == key
                        && owner.panel == panel.frame().id
                        && owner.pane == panel.focus()
                });
                let same_stamp = previous.stamp.as_ref().is_some_and(|stamp| {
                    stamp.surface == surface
                        && stamp.panel == panel.frame().revision
                        && stamp.menu.as_ref().map(|(id, level)| (*id, level.as_str())) == menu
                });
                if same_owner && same_stamp && previous.fold.as_deref() == fold {
                    return;
                }
                let owner = Owner {
                    project,
                    generation,
                    key: key.cloned(),
                    panel: panel.frame().id.clone(),
                    pane: panel.focus().to_owned(),
                };
                let stamp = Stamp {
                    surface,
                    panel: panel.frame().revision,
                    menu: menu.map(|(id, level)| (id, level.to_owned())),
                };
                (
                    Some(owner),
                    Some(stamp),
                    panel.controls(),
                    fold.map(str::to_owned),
                )
            }
            None if previous.owner.is_none() => return,
            None => (None, None, vec![], None),
        };
        let same_bindings = previous.owner == owner
            && previous.declarations == declarations
            && previous.fold == fold;
        fn menu(stamp: &Option<Stamp>) -> Option<&(u64, String)> {
            stamp.as_ref().and_then(|s| s.menu.as_ref())
        }
        if same_bindings && menu(&previous.stamp) == menu(&stamp) {
            self.plugins.panel_controls.stamp = stamp;
            return;
        }
        let prefix = owner.as_ref().map(Owner::prefix).unwrap_or_default();
        let target = owner.as_ref().map(|owner| {
            Arc::<str>::from(format!("{}:{prefix}:{:?}", owner.generation, menu(&stamp)))
        });
        if same_bindings {
            self.plugins.panel_controls.stamp = stamp;
            self.plugins.panel_controls.target = target;
            return;
        }
        let mut controls = Controls {
            owner,
            stamp,
            target,
            declarations,
            fold,
            ..Default::default()
        };
        if let Some(key) = &controls.fold
            && let Ok(binding) = Binding::new(Layer::Profile, key, "panel.fold")
        {
            let mut binding = binding.focus("native").when("host.panel_fold").unwrap();
            binding.origin = Some(ORIGIN.into());
            controls.assignments.push(binding);
        }
        let registry = Arc::make_mut(&mut self.command_registry);
        for id in previous.registered.keys() {
            registry.unregister(id);
        }
        let mut names = BTreeMap::new();
        for control in &controls.declarations {
            let role = match control.kind {
                ControlKind::Binding(_) => "binding",
                ControlKind::Button(_) => "button",
                ControlKind::Menu => "menu",
                ControlKind::Append => {
                    for key in &control.keys {
                        if let Ok(binding) = Binding::new(Layer::Profile, key, "panel.apply_hunk") {
                            let mut binding =
                                binding.focus("native").when("host.panel_browse").unwrap();
                            binding.args = serde_json::json!({"append":true});
                            binding.origin = Some(ORIGIN.into());
                            controls.assignments.push(binding);
                        }
                    }
                    continue;
                }
                ControlKind::Ignore => "ignore",
            };
            let base = if let Some(title) = &control.title {
                format!("{prefix}.title.{}", segment(title))
            } else if control.kind == ControlKind::Menu {
                format!(
                    "{prefix}.{role}.{}.{}",
                    segment(&control.pane),
                    segment(&control.action)
                )
            } else {
                format!("{prefix}.{role}.{}", segment(&control.action))
            };
            let sequence = names.entry(base.clone()).or_insert(0);
            *sequence += 1;
            let id = if *sequence == 1 {
                base
            } else {
                format!("{base}.{sequence}")
            };
            if control.kind != ControlKind::Ignore {
                let def = Definition::new(control.label.clone(), TargetKind::Project)
                    .sources([OriginKind::User])
                    .permission("panel.activate")
                    .risk(Risk::Medium);
                let Ok(()) = registry.register_named::<NoArgs, ()>(
                    &id,
                    def,
                    |ws, req, _| {
                        if let Some(control) = ws.plugins.panel_controls.registered.get(&req.id)
                            && control.kind == ControlKind::Menu
                        {
                            super::commands::authorize_menu(
                                req,
                                ws.native_overlay()
                                    .and_then(|p| p.menu_action(&control.action)),
                            )?;
                        }
                        (ws.current_panel(req)
                            && ws
                                .plugins
                                .panel_controls
                                .registered
                                .get(&req.id)
                                .is_some_and(|control| match control.kind {
                                    ControlKind::Menu => {
                                        ws.native_overlay().is_some_and(|p| p.context_open())
                                    }
                                    _ => {
                                        ws.panel_browsing()
                                            && ws.native_overlay().is_some_and(|panel| {
                                                panel.control_target_enabled(control)
                                            })
                                    }
                                }))
                        .then_some(())
                        .ok_or_else(|| Failure::unavailable("inactive_focus"))
                    },
                    |ws, ui, req, _| {
                        let Some(control) =
                            ws.plugins.panel_controls.registered.get(&req.id).cloned()
                        else {
                            return Execution::failure(Failure::unavailable("inactive_focus"));
                        };
                        let scroll = ws.native_cursor_scroll();
                        let Some(effects) = ws
                            .native_overlay_mut()
                            .and_then(|panel| panel.activate_control(&control))
                        else {
                            return Execution::failure(Failure::unavailable("inactive_focus"));
                        };
                        ws.finish_native_input(effects, scroll, req.call.clone(), ui.window, ui.cx)
                    },
                ) else {
                    continue;
                };
                controls.registered.insert(id.clone(), control.clone());
            }
            for key in &control.keys {
                let binding = if control.kind == ControlKind::Ignore {
                    Binding::unbind(Layer::Profile, key)
                } else {
                    Binding::new(Layer::Profile, key, &id)
                };
                if let Ok(binding) = binding {
                    let mut binding = binding
                        .focus("native")
                        .when(if control.kind == ControlKind::Menu {
                            "host.panel_menu"
                        } else {
                            "host.panel_browse"
                        })
                        .unwrap();
                    binding.origin = Some(ORIGIN.into());
                    controls.assignments.push(binding);
                }
            }
        }
        let replace = !previous.assignments.is_empty() || !controls.assignments.is_empty();
        self.plugins.panel_controls = controls;
        if replace {
            self.reapply_panel_bindings();
        }
    }

    pub(in crate::grid::workspace) fn reapply_panel_bindings(&mut self) {
        let controls = &self.plugins.panel_controls;
        let map = self.keymap.resolver.map();
        if controls.assignments.is_empty()
            && !map.bindings().any(|b| b.origin.as_deref() == Some(ORIGIN))
        {
            return;
        }
        let keys = controls.assignments.iter().chain(
            map.bindings()
                .filter(|b| b.origin.as_deref() != Some(ORIGIN)),
        );
        self.keymap.resolver.replace(Keymap::new(keys.cloned()));
        let hints = self.command_hints();
        let assigned = controls
            .registered
            .iter()
            .filter_map(|(id, control)| {
                let label = if let Some(title) = &control.title {
                    format!("title:{title}")
                } else {
                    match control.kind {
                        ControlKind::Menu => control.action.clone(),
                        ControlKind::Button(index) => format!("button:{index}:{}", control.action),
                        _ => return None,
                    }
                };
                Some((label, hints.primary(id)))
            })
            .collect();
        if let Some(panel) = self.native_overlay_mut() {
            panel.set_assigned_keys(assigned);
        }
    }
}
