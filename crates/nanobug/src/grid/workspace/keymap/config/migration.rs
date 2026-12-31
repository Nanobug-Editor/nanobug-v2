//! Convert applied plugin settings through the same locked update as ordinary user edits.
use super::{Context, Entry, Location, Path, Problem, Window, Workspace};
use crate::grid::workspace::plugins::shortcuts;
use nanobug::plugins::{package::command_id, session::ShortcutMigration};

impl Workspace {
    pub(in crate::grid::workspace) fn migrate_plugin_shortcuts(
        &mut self,
        journal: &Path,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut error = Problem::read(journal);
        if self.keymap.config.data.is_none() {
            return;
        }
        let mut fallback = Vec::new();
        let result = (|| -> anyhow::Result<()> {
            let Some(migration) = ShortcutMigration::load(journal)? else {
                return Ok(());
            };
            let mut rows = self.keymap_bindings(Location::Global)?.to_vec();
            let start = rows.len();
            for (namespace, shortcuts) in migration.applied() {
                for (local, raw) in shortcuts {
                    let id = command_id(namespace, local);
                    if rows.iter().any(|entry| entry.command.as_ref() == Some(&id)) {
                        continue;
                    }
                    let keys = if raw.is_empty() {
                        String::new()
                    } else {
                        shortcuts::legacy_keys(raw)
                            .ok_or_else(|| anyhow::anyhow!("invalid shortcut"))?
                    };
                    rows.push(Entry {
                        keys,
                        command: Some(id),
                        replace_default: true,
                        unbind: raw.is_empty(),
                        ..Entry::default()
                    });
                }
            }
            let extra = rows[start..].to_vec();
            let plan = self.prepare_keymap_bindings(Location::Global, rows)?;
            fallback = extra;
            if let Some(user) = plan.path() {
                error = Problem::write(user);
            }
            migration.commit(|| Ok(self.commit_keymap(plan, window, cx)?))
        })();
        if result.is_err() {
            if !fallback.is_empty() {
                self.keymap.config.legacy.bindings = fallback;
                self.publish_keymap(window, cx);
            }
            self.report_keymap_errors(vec![error], window, cx);
        }
    }
}
