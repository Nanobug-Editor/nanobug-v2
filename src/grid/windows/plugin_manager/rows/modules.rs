//! Runtime details are a disclosure at the start of Info. Only actionable faults expand it.
use super::*;
use crate::ui::text::UNITS_PER_COLUMN;
use std::cell::RefCell;

#[derive(Default)]
pub(in crate::grid::windows::plugin_manager) struct Disclosure(RefCell<Group>);

#[derive(Default)]
struct Group {
    namespace: String,
    faults: Vec<(Key, String)>,
    expanded: bool,
}

impl Disclosure {
    /// Preserve a manual fold through unrelated session updates. A new fault or
    /// recovery starts a new state, including a recurrence of the same error.
    fn expanded(&self, namespace: &str, faults: Vec<(Key, String)>) -> bool {
        let mut group = self.0.borrow_mut();
        if group.namespace != namespace || group.faults != faults {
            group.expanded = !faults.is_empty();
            group.namespace = namespace.to_owned();
            group.faults = faults;
        }
        group.expanded
    }
}

impl ManagerWindow {
    pub(in crate::grid) fn toggle_modules(&mut self) {
        let group = self.inspector.modules.0.get_mut();
        group.expanded = !group.expanded;
    }
}

/// A wrapped line keeps the same retry target as the first line. The disclosure
/// tracks the original message so resizing cannot reopen a manually folded group.
fn retry_rows(
    ui: &RowContext<'_>,
    details: &mut Vec<Row>,
    text: &str,
    action: &dyn Fn() -> Action,
) {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut rest = text.as_str();
    let mut indent = "    ";
    while !rest.is_empty() {
        let end = ui.module_text.map_or(rest.len(), |(spacing, width)| {
            let units = width.saturating_sub(indent.len()) * UNITS_PER_COLUMN;
            let end = spacing
                .fitting_cells(rest, units)
                .last()
                .map_or(rest.len(), |cell| cell.byte + cell.text.len());
            if end == rest.len() || rest[end..].starts_with(' ') {
                return end;
            }
            rest[..end]
                .rfind(' ')
                .filter(|&i| i > end / 2)
                .unwrap_or(end)
        });
        details.push(row(
            format!("{indent}{}", &rest[..end]),
            "",
            Target::RetryModule(action()),
        ));
        rest = rest[end..].trim_start();
        indent = "      ";
    }
}

pub(super) fn section(ui: &RowContext<'_>, namespace: &str, record: &Installed) -> Vec<Row> {
    let modules = &record.release.manifest.modules;
    if modules.is_empty() {
        return Vec::new();
    }
    let mut details = Vec::new();
    let mut faults = Vec::new();
    let retry = i18n::text("plugin_manager.retry");
    for module in modules {
        if ui.projects.is_empty() {
            details.push(row(format!("  {}", module.id), "", Target::None));
        }
        for project in ui.projects {
            let key = Key {
                namespace: namespace.into(),
                instance: Instance {
                    project: project.id,
                    module: module.id.clone(),
                },
            };
            let state = ui.view.modules.get(&key);
            let rule = ui.view.rule_warnings.get(&key).map(String::as_str);
            let (status, reason) = module_labels(state, rule);
            let title = project
                .root
                .file_name()
                .unwrap_or(project.root.as_os_str())
                .to_string_lossy();
            let target = if ui.active == Some(project.id) && ui.view.surfaces.contains_key(&key) {
                Target::Surface(key.clone())
            } else {
                Target::None
            };
            details.push(row(
                format!("  {}  ·  {title}  ·  {status}", module.id),
                reason,
                target,
            ));
            let mut problem =
                |details: &mut Vec<Row>, label: &str, reason: &str, action: &dyn Fn() -> Action| {
                    let text = format!("[{label}] {reason}");
                    retry_rows(ui, details, &text, action);
                    faults.push((key.clone(), text));
                };
            if rule.is_some() || matches!(state, Some(State::Failed(_) | State::Recovering)) {
                problem(&mut details, retry, reason, &|| {
                    Action::Retry(namespace.into())
                });
            }
            if let Some(error) = ui.view.analyzer_errors.get(&key) {
                problem(
                    &mut details,
                    i18n::text("editor.language_server_retry"),
                    error,
                    &|| Action::Retry(namespace.into()),
                );
            }
            if let Some(error) = ui.view.settings_errors.get(&key) {
                problem(
                    &mut details,
                    i18n::text("plugin_manager.retry_module_settings"),
                    error,
                    &|| Action::RetrySettings(key.clone()),
                );
            }
            for (name, tool) in ui.view.background_tools.get(&key).into_iter().flatten() {
                use BackgroundToolPhase::*;
                let phase = i18n::text(match tool.phase {
                    Starting => "plugin_manager.tool_starting",
                    Synchronizing => "plugin_manager.tool_sync",
                    Ready => "plugin_manager.tool_ready",
                    Recovering => "plugin_manager.tool_recovering",
                    Suspended => "plugin_manager.tool_suspended",
                    Paused => "plugin_manager.tool_paused",
                });
                if tool.phase == Paused {
                    let cause = if tool.memory_paused {
                        i18n::text("plugin_manager.tool_memory_paused")
                    } else {
                        phase
                    };
                    problem(&mut details, retry, &format!("{name} · {cause}"), &|| {
                        Action::RetryBackgroundTool(key.clone(), name.clone())
                    });
                } else {
                    let usage = tool.private_bytes.map_or_else(
                        || phase.to_owned(),
                        |bytes| {
                            i18n::format(
                                "plugin_manager.tool_memory",
                                &[
                                    ("phase", &phase),
                                    ("mib", &format!("{:.1}", bytes as f64 / 1_048_576.)),
                                    ("memory", &memory_label()),
                                ],
                            )
                        },
                    );
                    details.push(row(format!("    {name}  ·  {usage}"), phase, Target::None));
                }
            }
        }
    }
    let warning = !faults.is_empty();
    let expanded = ui.manager.inspector.modules.expanded(namespace, faults);
    let marker = if expanded { "▾" } else { "▸" };
    let label = i18n::format("plugin_manager.module_status", &[("count", &modules.len())]);
    let alert = if warning { "  !" } else { "" };
    let mut rows = vec![row(
        format!("{marker} {label}{alert}"),
        "",
        Target::ToggleModules,
    )];
    if expanded {
        if ui.projects.is_empty() {
            rows.push(row(
                i18n::text("plugin_manager.modules_open_project"),
                "",
                Target::None,
            ));
        }
        rows.extend(details);
    }
    rows
}
