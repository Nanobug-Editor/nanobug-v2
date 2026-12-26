//! Index-only filtering. A draft never changes the applied list until validation succeeds.
use super::{HistoryEntry, HistoryWindow, records::status};
use nanobug::{file_history::HistorySource, i18n};
use nanobug_plugin_sdk::panel::FileStatus;
use std::path::Path;
use time::{Date, OffsetDateTime, UtcOffset};

#[derive(Clone, Default, PartialEq, Eq)]
pub(super) struct Filter {
    pub text: String,
    pub since: String,
    pub until: String,
    pub source: Option<HistorySource>,
    pub status: Option<FileStatus>,
    pub notes: bool,
    from: Option<Date>,
    through: Option<Date>,
    needle: String,
}

pub(super) fn local_time(ms: u64) -> OffsetDateTime {
    let utc = OffsetDateTime::from_unix_timestamp((ms / 1000) as i64)
        .unwrap_or(OffsetDateTime::UNIX_EPOCH);
    utc.to_offset(UtcOffset::local_offset_at(utc).unwrap_or(UtcOffset::UTC))
}

fn parse_date(value: &str) -> anyhow::Result<Option<Date>> {
    let value = value.trim();
    if value.is_empty() {
        return Ok(None);
    }
    let parse = || {
        let mut fields = value.split('-');
        let year = fields.next()?;
        let month = fields.next()?;
        let day = fields.next()?;
        if year.len() != 4
            || month.len() != 2
            || day.len() != 2
            || fields.next().is_some()
            || ![year, month, day]
                .iter()
                .all(|part| part.bytes().all(|ch| ch.is_ascii_digit()))
        {
            return None;
        }
        Date::from_calendar_date(
            year.parse().ok()?,
            time::Month::try_from(month.parse::<u8>().ok()?).ok()?,
            day.parse().ok()?,
        )
        .ok()
    };
    parse()
        .map(Some)
        .ok_or_else(|| anyhow::anyhow!(i18n::text("file_history.invalid_date")))
}

impl Filter {
    pub(super) fn active(&self) -> bool {
        !self.needle.is_empty()
            || self.from.is_some()
            || self.through.is_some()
            || self.notes
            || self.source.is_some()
            || self.status.is_some()
    }

    fn validate(&mut self) -> anyhow::Result<()> {
        self.from = parse_date(&self.since)?;
        self.through = parse_date(&self.until)?;
        anyhow::ensure!(
            !matches!((self.from,self.through),(Some(a),Some(b)) if a>b),
            i18n::text("file_history.invalid_date")
        );
        self.needle = self.text.trim().replace('\\', "/").to_lowercase();
        Ok(())
    }

    pub(super) fn matches(&self, entry: &HistoryEntry, project: &Path) -> bool {
        if self.source.is_some_and(|s| entry.source != s)
            || self.status.is_some_and(|kind| kind != status(entry))
            || self.notes && entry.label.as_deref().is_none_or(|s| s.trim().is_empty())
        {
            return false;
        }
        if self.from.is_some() || self.through.is_some() {
            let date = local_time(entry.timestamp_ms).date();
            if self.from.is_some_and(|date0| date < date0)
                || self.through.is_some_and(|end| date > end)
            {
                return false;
            }
        }
        self.needle.is_empty()
            || entry
                .label
                .as_ref()
                .is_some_and(|s| s.to_lowercase().contains(&self.needle))
            || std::iter::once(&entry.path)
                .chain(&entry.previous_path)
                .any(|path| {
                    path.strip_prefix(project)
                        .unwrap_or(path)
                        .to_string_lossy()
                        .replace('\\', "/")
                        .to_lowercase()
                        .contains(&self.needle)
                })
    }
}

fn cycle<T: Copy + PartialEq>(current: Option<T>, choices: &[T]) -> Option<T> {
    let index = current
        .and_then(|v| choices.iter().position(|&c| c == v).map(|i| i + 1))
        .unwrap_or(0);
    choices.get(index).copied()
}

impl HistoryWindow {
    pub(super) fn filter_action(
        &mut self,
        action: &str,
        argument: &serde_json::Value,
    ) -> anyhow::Result<()> {
        if action == "filter" && self.changes.is_none() && self.comparison.is_none() {
            self.menu = false;
            self.filter_draft = Some(self.filter.clone());
            self.rebuild(Some("filter-query"));
            self.focus_filter_field();
            return Ok(());
        }
        if action == "filter_clear" {
            self.filter = Filter::default();
        } else {
            let Some(draft) = &mut self.filter_draft else {
                return Ok(());
            };
            let input = || {
                argument["text"]
                    .as_str()
                    .unwrap_or_default()
                    .replace(['\r', '\n'], "")
            };
            use HistorySource::*;
            match action {
                "filter_text" => {
                    draft.text = input();
                    return Ok(());
                }
                "filter_since" => {
                    draft.since = input();
                    return Ok(());
                }
                "filter_until" => {
                    draft.until = input();
                    return Ok(());
                }
                "filter_focus" => {
                    self.focus_filter_field();
                    return Ok(());
                }
                "filter_source" | "filter_kind" | "filter_notes" => {
                    match action {
                        "filter_source" => {
                            draft.source = cycle(
                                draft.source,
                                &[
                                    Saved,
                                    Checkpoint,
                                    ExternalChange,
                                    FileOperation,
                                    ManualLabel,
                                    BeforeRestore,
                                    Baseline,
                                    Protection,
                                ],
                            )
                        }
                        "filter_kind" => {
                            draft.status = cycle(
                                draft.status,
                                &[FileStatus::Added, FileStatus::Modified, FileStatus::Deleted],
                            )
                        }
                        _ => draft.notes = !draft.notes,
                    }
                    self.rebuild(Some("filter-options"));
                    return Ok(());
                }
                "filter_apply" => {
                    draft.validate()?;
                    self.filter = draft.clone();
                }
                "filter_cancel" => {}
                _ => return Ok(()),
            }
        }
        self.filter_draft = None;
        self.index_records();
        self.rebuild(Some("history"));
        Ok(())
    }

    pub(super) fn focus_filter_field(&mut self) {
        if !self.panel.accepts_text()
            && let Some(editor) = self.panel.editor_mut()
        {
            editor.edit(|vim, register| vim.key("A", register));
        }
    }
}

impl HistoryWindow {
    pub(super) fn filter_frame(
        &self,
        draft: &Filter,
        focus: Option<&str>,
    ) -> nanobug_plugin_sdk::panel::Panel {
        use super::view::{item, source_name};
        use nanobug_plugin_sdk::panel::{
            Axis, Content, Layout, LayoutItem, Pane, Panel, Size, TextDocument,
        };
        let mut panes = Vec::new();
        let mut children = Vec::new();
        for (id, key, value, action) in [
            (
                "filter-query",
                "file_history.filter_keyword",
                &draft.text,
                "filter_text",
            ),
            (
                "filter-from",
                "file_history.filter_from",
                &draft.since,
                "filter_since",
            ),
            (
                "filter-to",
                "file_history.filter_to",
                &draft.until,
                "filter_until",
            ),
        ] {
            panes.push(Pane {
                id: id.into(),
                title: i18n::text(key).into(),
                content: Content::Text {
                    document: TextDocument {
                        id: format!("history-{id}"),
                        text: value.clone(),
                        revision: self.revision,
                        on_change: Some(action.into()),
                        read_only: false,
                        ..Default::default()
                    }
                    .into(),
                },
                on_focus: Some("filter_focus".into()),
                bindings: Vec::new(),
            });
            children.push(LayoutItem {
                size: Size::Fixed(3),
                node: Layout::Pane { id: id.into() },
            });
        }
        let mut source = item("file_history.filter_source", "filter_source");
        source.label.push_str(&format!(
            " · {}",
            draft
                .source
                .map_or(i18n::text("file_history.filter_any"), source_name)
        ));
        let mut kind = item("file_history.filter_kind", "filter_kind");
        let name = match draft.status {
            None => "file_history.filter_any",
            Some(FileStatus::Added) => "file_history.added",
            Some(FileStatus::Modified) => "file_history.modified",
            Some(FileStatus::Deleted) => "file_history.deleted",
        };
        kind.label.push_str(&format!(" · {}", i18n::text(name)));
        let mut notes = item("file_history.filter_notes", "filter_notes");
        notes.label = format!("{} {}", if draft.notes { "☑" } else { "☐" }, notes.label);
        panes.push(Pane {
            id: "filter-options".into(),
            title: String::new(),
            content: Content::Buttons {
                items: vec![
                    source,
                    kind,
                    notes,
                    item("file_history.filter_apply", "filter_apply"),
                    item("file_history.filter_clear", "filter_clear"),
                    item("file_history.filter_cancel", "filter_cancel"),
                ],
            },
            on_focus: None,
            bindings: vec![],
        });
        children.push(LayoutItem {
            size: Size::Fixed(2),
            node: Layout::Inline {
                id: "filter-options".into(),
            },
        });
        Panel {
            id: "builtin-file-history-filter".into(),
            revision: self.revision,
            layout: Layout::Frame {
                title: i18n::text("file_history.filter_title").into(),
                child: Box::new(Layout::Split {
                    axis: Axis::Vertical,
                    children,
                }),
            },
            panes,
            focus: focus.map(str::to_owned),
            focus_revision: self.revision,
            hints: i18n::text("file_history.filter_hints").into(),
            on_escape: Some("filter_cancel".into()),
            ..Default::default()
        }
    }
}
