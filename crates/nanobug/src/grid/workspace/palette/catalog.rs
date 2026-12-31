//! Resolve command metadata while the originating window, rather than the popup, has focus.
use super::{Call, Row, Source, Workspace, i18n, json};
use nanobug::commands::{Failure, Risk};

fn reason(error: &Failure) -> String {
    // Handler-supplied prose and arguments are never copied into the palette.
    let label = match error.code.as_str() {
        "missing_filename" => "palette.missing_filename",
        "read_only_file" => "palette.read_only_file",
        "read_only_preview" => "editor.read_only_preview",
        "save_in_progress" => "palette.save_in_progress",
        "no_conflict" => "palette.no_conflict",
        "reload_not_safe" => "palette.reload_not_safe",
        "empty_history" => "shortcut_feedback.empty_history",
        "empty_group_history" => "shortcut_feedback.empty_group_history",
        "stale_group" => "shortcut_feedback.stale_group",
        "permission_denied" | "not_visible" | "source_denied" => "shortcut_feedback.denied",
        "palette_closed" | "modal_busy" => "palette.wrong_window",
        "literal_input_unavailable" => "palette.insert_only",
        "vim_unavailable" => "palette.vim_mode",
        "plain_editor_unavailable" => "palette.plain_mode",
        "empty_selection" => "palette.empty_selection",
        "results_unavailable" => "palette.results_only",
        "find_closed" => "palette.find_closed",
        "plugin_context" => "palette.plugin_context",
        "project_unavailable"
        | "inactive_target"
        | "pane_unavailable"
        | "inactive_pane"
        | "document_unavailable"
        | "inactive_focus"
        | "no_fullscreen_target" => "palette.inactive",
        _ => "shortcut_feedback.unavailable",
    };
    let code = &error.code;
    if label == "shortcut_feedback.unavailable"
        && code.len() <= 64
        && code.bytes().all(|ch| ch.is_ascii_lowercase() || ch == b'_')
    {
        format!("{} · {code}", i18n::text(label))
    } else {
        i18n::text(label).into()
    }
}

impl Workspace {
    pub(super) fn palette_rows(&self) -> Vec<Row> {
        let hints = self.command_hints();
        let call = Call::user(Source::Palette);
        let mut rows = Vec::new();
        for def in self.command_registry().definitions() {
            if self.command_title(&def.id).is_none() {
                continue;
            };
            let mut variants = vec![(&def.id, json!({}))];
            variants.extend(def.aliases.iter().map(|alias| (&alias.id, json!({}))));
            for (_, binding) in hints.routes(&def.id) {
                let Some(id) = &binding.command else { continue };
                if !variants
                    .iter()
                    .any(|(other, args)| def.same_preset(other, args, id, &binding.args))
                    && self
                        .command_registry()
                        .validate_preset(id, &binding.args)
                        .is_ok()
                {
                    variants.push((id, binding.args.clone()));
                }
            }
            for (id, args) in variants {
                let Some(title) = self.command_title_for(id, &args) else {
                    continue;
                };
                // The list closes before execution. A missing argument must never make
                // a local control available in the original editor or file manager.
                let review = if [
                    super::RUN.id,
                    super::MOVE.id,
                    super::CLOSE.id,
                    super::DETAILS.id,
                ]
                .contains(&id.as_str())
                {
                    Err(Failure::unavailable("palette_closed"))
                } else {
                    self.command_registry().review(id, &args, &call, self)
                };
                let disabled = match &review {
                    Err(error) => Some(reason(error)),
                    Ok(r) if r.risk == Risk::Unknown => {
                        Some(i18n::text("palette.unknown_risk").into())
                    }
                    _ => None,
                };
                let target = review.ok().map(|r| r.target);
                rows.push(Row {
                    id: id.clone(),
                    title: title.to_owned(),
                    keys: hints.keys(id, &args),
                    args,
                    target,
                    registration: self.command_registry().registration(id),
                    disabled,
                });
            }
        }
        rows
    }
}
