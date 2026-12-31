//! The shared history store owns policy and accounting. Settings owns pending user decisions.
use super::Workspace;
use crate::grid::{
    render::MessageLevel,
    windows::settings::{Action, Changes, Field, Kind, Page},
};
use anyhow::{Context as _, Result, ensure};
use gpui::{Context, Window};
use nanobug::{
    file_history::{HistoryUsage, PolicyPreview, RetentionPolicy},
    i18n,
};
use serde_json::{Value, json};

pub(super) const PAGE: &str = "core.file_history";
const GIGABYTE: u64 = 1024 * 1024 * 1024;

#[derive(Default)]
pub(in crate::grid::workspace) struct HistorySettings {
    pub(super) usage: Option<HistoryUsage>,
    pub(super) pending: Option<(Action, PolicyPreview)>,
}

fn size(bytes: u64) -> String {
    if bytes >= GIGABYTE && bytes.is_multiple_of(GIGABYTE) {
        format!("{} GB", bytes / GIGABYTE)
    } else if bytes >= 1024 * 1024 {
        format!("{:.2} MB ({bytes} B)", bytes as f64 / 1048576.)
    } else {
        format!("{bytes} B")
    }
}

pub(super) fn page(usage: &HistoryUsage) -> Page {
    let defaults = RetentionPolicy::default();
    let policy = &usage.policy;
    let field = |id: &str, key: &'static str, kind: Kind, value: Value, default: Value| Field {
        id: id.into(),
        label: i18n::text(key).into(),
        kind,
        value,
        default,
    };
    let info = json!(format!(
        "{}  {} / {}",
        i18n::text("file_history.settings_usage"),
        size(usage.used_bytes),
        size(policy.max_bytes)
    ));
    let positive = Kind::Number {
        min: 1,
        max: i64::MAX,
    };
    Page {
        id: PAGE.into(),
        path: vec![i18n::text("file_history.settings_page").into()],
        fields: vec![
            field(
                "capacity",
                "file_history.settings_capacity",
                Kind::Decimal { min: 0, max: 10 },
                json!(policy.max_bytes as f64 / GIGABYTE as f64),
                json!(defaults.max_bytes as f64 / GIGABYTE as f64),
            ),
            field(
                "days",
                "file_history.settings_age",
                positive.clone(),
                json!(policy.max_age_days),
                json!(defaults.max_age_days),
            ),
            field(
                "hours",
                "file_history.settings_snapshot",
                positive.clone(),
                json!(policy.max_snapshot_hours),
                json!(defaults.max_snapshot_hours),
            ),
            field(
                "count",
                "file_history.settings_count",
                positive,
                json!(policy.max_entries_per_file),
                json!(defaults.max_entries_per_file),
            ),
            field(
                "usage",
                "file_history.settings_usage",
                Kind::Info,
                info.clone(),
                info,
            ),
        ],
    }
}

fn next_policy(previous: &RetentionPolicy, changes: &Changes) -> Result<RetentionPolicy> {
    let mut policy = previous.clone();
    for (key, value) in changes {
        let required = || {
            value
                .as_u64()
                .filter(|n| *n > 0)
                .context("Invalid retention value")
        };
        match key.as_str() {
            "capacity" => {
                let invalid = i18n::text("file_history.settings_invalid");
                let n = value.as_f64().context(invalid)?;
                ensure!(n > 0. && n <= 10., invalid);
                policy.max_bytes = (n * GIGABYTE as f64).round() as u64;
                ensure!(policy.max_bytes > 0, invalid);
            }
            "days" => policy.max_age_days = required()?,
            "hours" => policy.max_snapshot_hours = required()?,
            "count" => policy.max_entries_per_file = usize::try_from(required()?)?,
            _ => anyhow::bail!("Unknown history setting {key}"),
        }
    }
    Ok(policy)
}

impl Workspace {
    pub(super) fn begin_history_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.history_settings = HistorySettings::default();
        let Some(store) = self.file_history.store.clone() else {
            return;
        };
        let generation = self.settings_generation;
        let read = cx.background_executor().spawn(async move { store.usage() });
        cx.spawn_in(window, async move |view, cx| {
            let result = read.await;
            let _ = cx.update(|window, cx| {
                view.update(cx, |ws, cx| {
                    if generation != ws.settings_generation || ws.settings.is_none() {
                        return;
                    }
                    match result {
                        Ok(usage) => {
                            ws.settings
                                .as_mut()
                                .unwrap()
                                .append_pages(vec![page(&usage)]);
                            ws.history_settings.usage = Some(usage);
                            ws.repaint_settings(window, cx);
                        }
                        Err(error) => {
                            ws.show_notice(MessageLevel::Warning, format!("{error:#}"), window, cx)
                        }
                    }
                })
            });
        })
        .detach();
    }

    pub(super) fn preview_history_settings(
        &mut self,
        action: Action,
        changes: &Changes,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use nanobug::commands::Failure;
        let Some(store) = self.file_history.store.clone() else {
            self.finish_settings_request(Err(Failure::unavailable("no_history")));
            return;
        };
        let Some(usage) = &self.history_settings.usage else {
            self.finish_settings_request(Err(Failure::unavailable("no_history")));
            return;
        };
        let policy = usage.policy.clone();
        let next = match next_policy(&policy, changes) {
            Ok(next) => next,
            Err(error) => {
                self.show_notice(MessageLevel::Warning, format!("{error:#}"), window, cx);
                self.finish_settings_request(Err(Failure::failed("history_preview_invalid")));
                return;
            }
        };
        self.settings_writing = true;
        let generation = self.settings_generation;
        let check = cx
            .background_executor()
            .spawn(async move { store.preview_policy(next) });
        cx.spawn_in(window, async move |view, cx| {
            let result = check.await;
            let _ = cx.update(|window, cx| {
                view.update(cx, |ws, cx| {
                    if generation != ws.settings_generation {
                        return;
                    }
                    ws.settings_writing = false;
                    if ws.settings_requests.iter().any(|done| done.is_cancelled()) {
                        ws.finish_settings_request(Err(Failure::cancelled()));
                        ws.close_after_settings = false;
                        return;
                    }
                    let Some(form) = &mut ws.settings else {
                        return;
                    };
                    match result {
                        Ok(preview) if preview.previous_policy() != &policy => {
                            ws.close_after_settings = false;
                            let refreshed = preview.previous_usage();
                            form.refresh_saved_page(page(&refreshed));
                            ws.history_settings.usage = Some(refreshed);
                            ws.repaint_settings(window, cx);
                            ws.finish_settings_request(Err(Failure::failed(
                                "history_preview_stale",
                            )));
                            ws.show_notice(
                                MessageLevel::Warning,
                                i18n::text("file_history.settings_stale").into(),
                                window,
                                cx,
                            );
                        }
                        Ok(preview)
                            if preview.decreases_capacity()
                                || preview.report().removed_records > 0 =>
                        {
                            let prompt = [
                                format!(
                                    "{}  {}",
                                    i18n::text("file_history.settings_remove"),
                                    preview.report().removed_records
                                ),
                                format!(
                                    "{}  {}",
                                    i18n::text("file_history.settings_free"),
                                    size(preview.released_bytes())
                                ),
                            ];
                            form.show_cleanup(Some(prompt));
                            ws.history_settings.pending = Some((action, preview));
                            ws.repaint_settings(window, cx);
                        }
                        Ok(preview) => ws.submit_settings(action, Some(preview), window, cx),
                        Err(error) => {
                            ws.close_after_settings = false;
                            ws.finish_settings_request(Err(Failure::failed(
                                "history_preview_failed",
                            )));
                            ws.show_notice(MessageLevel::Warning, format!("{error:#}"), window, cx);
                        }
                    }
                })
            });
        })
        .detach();
    }
}
