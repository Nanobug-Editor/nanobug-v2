//! The root search is retained under the physical bindings and operator aliases.
use super::{Context, Kind, Palette, Row, Window, Workspace, i18n, json};
use std::collections::HashMap;

fn shortcut(id: &str, title: &str, keys: Vec<String>) -> Row {
    Row {
        id: id.to_owned(),
        title: title.to_owned(),
        keys,
        registration: None,
        target: None,
        args: json!({}),
        disabled: None,
    }
}

impl Workspace {
    pub(super) fn toggle_details(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.finish_text_input(window, cx);
        let Some(mut palette) = self.palette.take() else {
            return;
        };
        if palette.kind() == Kind::Commands || palette.can_expand() {
            palette = self.show_key_details(palette);
        } else {
            palette.back();
        }
        self.palette = Some(palette);
        self.sync(window, cx);
    }

    pub(super) fn show_key_details(&self, palette: Palette) -> Palette {
        let Some(selected) = palette.selected() else {
            return palette;
        };
        let title = selected.title.clone();
        let mut rows = Vec::new();
        for (index, keys) in selected.keys.iter().enumerate() {
            let label = if index == 0 {
                "palette.primary"
            } else {
                "palette.alternate"
            };
            rows.push(shortcut(
                &selected.id,
                i18n::text(label),
                vec![keys.clone()],
            ));
        }
        if rows.is_empty() {
            rows.push(shortcut(
                &selected.id,
                i18n::text("palette.unbound"),
                Vec::new(),
            ));
        }
        // Only the command list can open an operator. A repeated operator
        // (e.g. dd) is a terminal in this list, not another expandable action.
        if palette.kind() == Kind::Commands {
            let owner = self.shortcut_context();
            if owner.vim && owner.focus == "editor" && owner.mode == "normal" && !owner.vim_pending
            {
                let mut groups = HashMap::<_, usize>::new();
                // The same resolver used by the help examples ranks primaries first
                // after applying eligibility, explicit overrides and unbindings.
                for (keys, terminal) in self.vim_combinations(&selected.id, false) {
                    let Some(name) = self.command_title(terminal) else {
                        continue;
                    };
                    let index = *groups.entry(terminal).or_insert_with(|| {
                        rows.push(shortcut(terminal, name, Vec::new()));
                        rows.len() - 1
                    });
                    rows[index].keys.push(keys);
                }
            }
        }
        palette.details(title, rows)
    }
}
