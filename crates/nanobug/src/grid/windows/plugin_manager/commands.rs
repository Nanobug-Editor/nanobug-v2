//! Transient commands for the active project, independent of the package filter and detail tab.
use super::{
    ManagerWindow,
    rows::{Row, Target, row},
    view::ManagerView,
};
use crate::{
    grid::render::{Frame, Rect},
    ui::{
        components::{grid_key_hints::GridKeyHints, grid_view::GridView},
        theme::{ACCENT, MUTED, SELECTION, TEXT},
    },
};
use nanobug::{
    i18n,
    plugins::{
        package::{CommandContext, Installed},
        session::{InstanceCommands, Key, State, View},
    },
};
use nanobug_plugin_sdk::Instance;
use std::{collections::BTreeMap, sync::Arc};

pub(super) struct Menu {
    pub(super) previous: (usize, usize),
    scroll: GridView,
    installed: Arc<Vec<Installed>>,
    instances: Arc<BTreeMap<Key, Arc<InstanceCommands>>>,
    pub(super) rows: Vec<Row>,
}

impl ManagerWindow {
    pub(in crate::grid) fn showing_commands(&self) -> bool {
        self.commands.is_some()
    }

    pub(in crate::grid) fn open_commands(
        &mut self,
        view: &View,
        project: Option<u64>,
        context: Option<CommandContext>,
    ) {
        if self.commands.is_some() {
            return;
        }
        // Freeze the displayed choices until dismissal. A provider coming online must
        // never change which command a pending Enter or double click will execute.
        let mut rows = Vec::new();
        if let Some((project, context)) = project.zip(context) {
            let locale = i18n::locale().tag();
            for record in view.installed.iter().filter(|r| r.enabled) {
                let manifest = &record.release.manifest;
                let name = manifest.display(locale).0;
                for command in view
                    .user_commands(project, record)
                    .filter(|c| c.applies(context))
                {
                    let key = Key {
                        namespace: manifest.identity().namespace(),
                        instance: Instance {
                            project,
                            module: command.module.clone(),
                        },
                    };
                    if view.modules.get(&key) != Some(&State::Ready) {
                        continue;
                    }
                    let title = record.release.command_title(command, locale);
                    rows.push(row(title, name, Target::Command(key, command.id.clone())));
                }
            }
        }
        self.commands = Some(Menu {
            previous: (self.selection, self.offset),
            scroll: std::mem::take(&mut self.list_scroll),
            installed: view.installed.clone(),
            instances: view.command_instances.clone(),
            rows,
        });
        self.selection = 0;
        self.offset = 0;
    }

    /// Revalidate the selected package and module before passing it to normal command dispatch.
    pub(in crate::grid) fn selected_command(
        &self,
        view: &View,
        active: Option<u64>,
    ) -> Option<(Key, String)> {
        let menu = self.commands.as_ref()?;
        let Target::Command(key, id) = &menu.rows.get(self.selection)?.target else {
            return None;
        };
        let matches =
            |record: &&Installed| record.release.manifest.identity().namespace() == key.namespace;
        let before = menu.installed.iter().find(matches)?;
        let current = view.installed.iter().find(matches)?;
        let same = match (menu.instances.get(key), view.command_instances.get(key)) {
            (Some(prior), Some(live)) => live.same_registration(prior, id),
            (None, None) => true,
            _ => false,
        };
        (active == Some(key.instance.project)
            && same
            && current.enabled
            && current.grants == before.grants
            && current.release.digest == before.release.digest
            && view.modules.get(key) == Some(&State::Ready))
        .then(|| (key.clone(), id.clone()))
    }

    pub(in crate::grid) fn close_commands(&mut self) -> bool {
        let Some(menu) = self.commands.take() else {
            return false;
        };
        (self.selection, self.offset) = menu.previous;
        self.list_scroll = menu.scroll;
        true
    }
}

impl ManagerView<'_> {
    pub(super) fn draw_commands(
        &self,
        frame: &mut Frame,
        area: Rect,
        menu: &Menu,
    ) -> (Rect, Frame) {
        let entries = self.entries_area(area);
        let visible = self.plugin_list(entries.h, menu.rows.len()).range();
        let mut body = Frame::viewport(entries.w, entries.h + 1, visible.start);
        body.hide_theme_background();

        // Keep the plugin name visible even if two providers have identical command titles.
        let title = (entries.w / 4).min(24);
        let id = if entries.w >= 56 {
            entries.w * 2 / 3
        } else {
            entries.w
        };
        let columns = [
            (0..title.saturating_sub(1), "plugin_manager.command_plugin"),
            (title..id.saturating_sub(1), "plugin_manager.command_title"),
            (id..entries.w, "plugin_manager.command_id"),
        ];
        for (range, key) in &columns {
            if !range.is_empty() {
                frame.label(
                    1,
                    entries.x + range.start..entries.x + range.end,
                    i18n::text(key),
                    MUTED,
                    self.spacing,
                );
            }
        }
        for (y, index) in visible.enumerate() {
            let item = &menu.rows[index];
            let Target::Command(_, id) = &item.target else {
                continue;
            };
            let selected = index == self.manager.selection;
            if selected {
                body.tint(y, 0, entries.w, SELECTION);
            }
            let cells = [&item.description, &item.label, id];
            for ((range, _), text) in columns.iter().zip(cells) {
                if !range.is_empty() {
                    body.label(
                        y,
                        range.clone(),
                        &self.spacing.ellipsize(text, range.len()),
                        if selected { ACCENT } else { TEXT },
                        self.spacing,
                    );
                }
            }
        }
        if menu.rows.is_empty() {
            body.label(
                0,
                0..entries.w,
                i18n::text("plugin_manager.no_commands"),
                MUTED,
                self.spacing,
            );
        }
        let hints = GridKeyHints::fit(
            entries.w,
            self.presentation
                .keys
                .footer
                .iter()
                .map(|(action, key)| (i18n::text(action), key.as_str())),
            self.spacing,
        );
        frame.key_hints(
            area.h.saturating_sub(2),
            entries.x,
            &hints,
            (TEXT, TEXT),
            self.spacing,
        );
        (entries, body)
    }
}
