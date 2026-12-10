//! Rows for editor-side operations presented by the plugin window.

use super::{PluginCoordinator, Row, Target};
use crate::grid::windows::plugin_manager::rows::row;
use nanobug::i18n;

pub(super) fn rows(ui: &PluginCoordinator) -> Vec<Row> {
    if ui.credential_waiting {
        return vec![row(
            i18n::text("plugin_manager.saving_credential"),
            "",
            Target::None,
        )];
    }
    if ui.credential_draft.is_some() {
        return vec![
            row(
                i18n::text("plugin_manager.apply_credential"),
                i18n::text("plugin_manager.apply_credential_description"),
                Target::ApplyCredential,
            ),
            row(
                i18n::text("plugin_manager.continue_editing"),
                i18n::text("plugin_manager.continue_editing_description"),
                Target::EditCredential,
            ),
            row(
                i18n::text("plugin_manager.discard_credential"),
                i18n::text("plugin_manager.discard_credential_description"),
                Target::DiscardCredential,
            ),
        ];
    }
    if let Some(choices) = &ui.formatting.choices {
        return choices.rows();
    }
    if ui.file_busy {
        return vec![row(
            i18n::text("plugin_manager.applying_files"),
            "",
            Target::None,
        )];
    }
    if let Some(plan) = &ui.file_plan {
        return plan.rows();
    }
    if !ui.file_report.is_empty() {
        return ui
            .file_report
            .iter()
            .map(|line| row(line, line, Target::None))
            .collect();
    }
    if let Some(results) = &ui.language {
        return results.rows();
    }
    if let Some(outline) = &ui.outline {
        return outline.rows();
    }
    if let Some(plan) = &ui.edit_plan {
        return plan.rows();
    }
    if ui.edit_check.is_some() {
        return vec![row(
            i18n::text("plugin_manager.checking_files"),
            i18n::text("plugin_manager.cancel_check"),
            Target::None,
        )];
    }
    if let Some(close) = &ui.close_draft {
        if close.waiting {
            return vec![row(
                if close.draining {
                    i18n::text("plugin_manager.waiting_operations")
                } else {
                    i18n::text("plugin_manager.saving_inputs")
                },
                "",
                Target::None,
            )];
        }
        if close.draining {
            return vec![
                row(
                    i18n::text("plugin_manager.wait_operations"),
                    close
                        .error
                        .as_deref()
                        .unwrap_or(i18n::text("plugin_manager.wait_operations_description")),
                    Target::RetryDraftClose,
                ),
                row(
                    i18n::text("plugin_manager.cancel_close"),
                    i18n::text("plugin_manager.return_editing"),
                    Target::CancelDraftClose,
                ),
            ];
        }
        return vec![
            row(
                i18n::text("plugin_manager.retry_saving"),
                close
                    .error
                    .as_deref()
                    .unwrap_or(i18n::text("plugin_manager.save_failed")),
                Target::RetryDraftClose,
            ),
            row(
                i18n::text("plugin_manager.export_close"),
                i18n::text("plugin_manager.export_close_description"),
                Target::ExportDraft,
            ),
            row(
                i18n::text("plugin_manager.cancel_close"),
                i18n::text("plugin_manager.cancel_close_description"),
                Target::CancelDraftClose,
            ),
            row(
                i18n::text("plugin_manager.discard_close"),
                i18n::text("plugin_manager.discard_close_description"),
                Target::DiscardDraftClose,
            ),
        ];
    }
    Vec::new()
}
