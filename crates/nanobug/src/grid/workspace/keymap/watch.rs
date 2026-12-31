//! Coalesce native hints into one bounded wakeup. There is no idle timer or file scan.
use super::{Context, MessageLevel, Window, Workspace, i18n, storage::Change};
use nanobug::filesystem::{changes::DirectoryHints, normalized_path};
use std::{
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicU8, Ordering},
    },
    time::Duration,
};

pub(super) struct Watch {
    _hints: DirectoryHints,
    _task: gpui::Task<()>,
}

fn affected(root: &Path, changed: &Path, structural: bool) -> u8 {
    let path = normalized_path(changed);
    let Ok(relative) = path.strip_prefix(root) else {
        return 0;
    };
    if relative == Path::new("settings.toml") {
        return Change::SETTINGS.0;
    }
    if relative == Path::new("commands/user.toml") {
        return Change::COMMANDS.0;
    }
    if relative == Path::new("keymaps/user.toml") {
        return Change::USER.0;
    }
    // Windows sends a parent last-write hint for child updates. The recursive
    // subscription delivers the actual file too. Ignore the redundant parent.
    if structural && (relative == Path::new("keymaps") || relative == Path::new("commands")) {
        return Change::ALL.0 | Change::ROOT.0;
    }
    for (folder, group) in [
        ("keymaps/profiles", Change::PROFILES),
        ("keymaps/projects", Change::PROJECT),
        ("commands/projects", Change::COMMANDS),
    ] {
        if structural && relative == Path::new(folder)
            || relative.starts_with(folder) && relative.extension().is_some_and(|ext| ext == "toml")
        {
            return group.0;
        }
    }
    0
}

impl Workspace {
    pub(super) fn watch_keymaps(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(data) = self.keymap.config.data.as_deref() else {
            return;
        };
        let changes = Arc::new(AtomicU8::new(0));
        let pending = changes.clone();
        let (notify, wake) = async_channel::bounded(1);
        let subscribe = || -> anyhow::Result<DirectoryHints> {
            let data = nanobug::app_data::native_path(data)?;
            let root = normalized_path(&data);
            let directory = data.join("keymaps");
            let commands = data.join("commands");
            std::fs::create_dir_all(directory.join("profiles"))?;
            std::fs::create_dir_all(directory.join("projects"))?;
            std::fs::create_dir_all(commands.join("projects"))?;
            DirectoryHints::new(
                &[(&data, false), (&directory, true), (&commands, true)],
                move |paths, structural| {
                    let dirty = if paths.is_empty() {
                        Change::ALL.0
                    } else {
                        paths
                            .iter()
                            .fold(0, |acc, path| acc | affected(&root, path, structural))
                    };
                    if dirty != 0 {
                        pending.fetch_or(dirty, Ordering::Release);
                        let _ = notify.try_send(());
                    }
                },
            )
        };
        let Ok(hints) = subscribe() else {
            self.show_notice(
                MessageLevel::Warning,
                i18n::text("shortcut_feedback.watch_error").into(),
                window,
                cx,
            );
            return;
        };
        let executor = cx.background_executor().clone();
        let task = cx.spawn_in(window, async move |view, cx| {
            while wake.recv().await.is_ok() {
                executor.timer(Duration::from_millis(100)).await;
                let mut dirty = Change(changes.swap(0, Ordering::AcqRel));
                // Hints may arrive on separate handles and straddle the coalescing
                // interval. Read all related files under the same group lock.
                let linked = Change(
                    Change::COMMANDS.0 | Change::USER.0 | Change::PROJECT.0 | Change::PROFILES.0,
                );
                if dirty.has(linked) {
                    dirty.0 |= linked.0;
                }
                if dirty.0 == 0 {
                    continue;
                }
                loop {
                    let Ok(Ok((mut next, generation, registry))) = cx.update(|_, cx| {
                        view.update(cx, |ws, _| {
                            (
                                ws.keymap.config.clone(),
                                ws.keymap.generation,
                                ws.command_registry.clone(),
                            )
                        })
                    }) else {
                        return;
                    };
                    let snapshot = registry.clone();
                    let (next, (errors, replacement)) = executor
                        .spawn(async move {
                            let errors = next.load(dirty, &snapshot);
                            (next, errors)
                        })
                        .await;
                    let result = cx.update(|window, cx| {
                        view.update(cx, |ws, cx| {
                            // A direct write or project switch during the read supersedes its base.
                            if generation != ws.keymap.generation
                                || !Arc::ptr_eq(&registry, &ws.command_registry)
                            {
                                return false;
                            }
                            if ws.keymap.config != next {
                                if let Some(registry) = replacement {
                                    ws.command_registry = registry.into();
                                }
                                ws.keymap.config = next;
                                ws.publish_keymap(window, cx);
                            }
                            ws.report_keymap_errors(errors, window, cx);
                            if dirty.has(Change::ROOT) {
                                ws.watch_keymaps(window, cx);
                            }
                            true
                        })
                    });
                    if !matches!(result, Ok(Ok(false))) {
                        break;
                    }
                }
            }
        });
        self.keymap.watch = Some(Watch {
            _hints: hints,
            _task: task,
        });
    }
}
