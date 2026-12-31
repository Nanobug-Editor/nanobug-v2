//! The shortcut list and editor share the palette's clipped, animated viewport.
mod controls;
mod form;
mod rows;
pub(in crate::grid) mod sequences;
pub(in crate::grid) mod transfer;
pub(in crate::grid) use controls::Captions;
mod preferences;
pub(in crate::grid) use preferences::{Choice, Preferences};
mod view;
use super::{Kind, Palette, Row};
use crate::grid::keymap::{Entry, Location};
use nanobug::shortcuts::bindings::{Layer, Sequence, Stroke};
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(in crate::grid) enum Op {
    Record,
    Stop,
    Save,
    Edit,
    Close,
    Add,
    Delete,
    Unbind,
    Toggle,
    Primary,
    Search,
    Clear,
    Global,
    Project,
    Profiles,
    Vim,
    Reset,
    Confirm,
    Replace,
    More,
    Inspect,
    Provider,
    Composites,
    New,
    Bind,
    Input,
    Output,
    MoveUp,
    MoveDown,
    Copy,
    Execute,
    Local,
    Promote,
    Export,
    Import,
    Restore,
    ReviewImports,
}

impl Op {
    pub(in crate::grid) const SHORTCUTS: &[(Self, &'static str)] = &[
        (Self::More, "key_center.more"),
        (Self::Replace, "key_center.replace"),
        (Self::Reset, "key_center.reset"),
        (Self::Confirm, "key_center.confirm"),
        (Self::Record, "key_center.record"),
        (Self::Clear, "key_center.clear"),
        (Self::Add, "key_center.add"),
        (Self::Global, "key_center.global"),
        (Self::Project, "key_center.project"),
        (Self::Profiles, "key_center.profiles"),
        (Self::Vim, "key_center.vim"),
        (Self::Delete, "key_center.delete"),
        (Self::Unbind, "key_center.unbind"),
        (Self::Toggle, "key_center.toggle"),
        (Self::Primary, "key_center.primary"),
        (Self::Composites, "composites.open"),
        (Self::New, "composites.new"),
        (Self::Bind, "composites.bind"),
        (Self::Input, "composites.add_input"),
        (Self::Output, "composites.add_output"),
        (Self::MoveUp, "composites.up"),
        (Self::MoveDown, "composites.down"),
        (Self::Copy, "composites.copy"),
        (Self::Execute, "composites.execute"),
        (Self::Local, "composites.local"),
        (Self::Promote, "composites.promote"),
        (Self::Export, "transfer.export"),
        (Self::Import, "transfer.import"),
        (Self::ReviewImports, "transfer.review"),
        (Self::Restore, "transfer.restore"),
    ];
}

#[derive(Clone)]
pub(in crate::grid) struct Assignment {
    pub entry: Entry,
    pub layer: Option<Layer>,
    pub index: Option<usize>,
    pub origin: Option<String>,
}

pub(in crate::grid) struct Catalog {
    pub items: Vec<(Row, Assignment)>,
    pub prefs: Preferences,
}

pub(in crate::grid) struct Draft {
    pub registration: Option<nanobug::commands::Registration>,
    pub owner: Option<String>,
    pub source: Assignment,
    pub entry: Entry,
    pub adding: bool,
    fields: Vec<form::Field>,
    editing: bool,
    pub scope: Location,
    recording: Option<String>,
    record_timer: Option<gpui::Task<()>>,
}

pub(in crate::grid) struct Replacement {
    pub registration: Option<(String, nanobug::commands::Registration)>,
    pub conflicts: Vec<usize>,
    pub next: Vec<Entry>,
    pub description: String,
    pub from_editor: bool,
}

pub(in crate::grid) struct Review {
    pub replacement: Option<Replacement>,
    pub scope: Location,
    pub source: String,
    pub profile: Option<String>,
    pub entries: Vec<Entry>,
}

pub(super) enum Center {
    Review(Review),
    Transfer(Box<transfer::Page>),
    Sequences(Box<sequences::Page>),
    List {
        records: Vec<Assignment>,
        prefs: Preferences,
        scope: Location,
        search: bool,
    },
    Edit(Box<Draft>),
    Choose {
        choices: Vec<Choice>,
        current: Choice,
    },
}

impl Center {
    pub(super) fn accepts_text(&self) -> bool {
        matches!(self, Self::List { search: true, .. })
            || matches!(self, Self::Transfer(page) if page.editing)
            || matches!(self,Self::Edit(draft) if draft.editing)
            || matches!(self, Self::Sequences(page) if page.accepts_text())
    }
}

impl Palette {
    /// A page change can keep both the selection index and the keymap browse mode.
    pub(in crate::grid) fn center_target(&self) -> impl PartialEq + use<> {
        let choice = match self.center.as_deref() {
            Some(Center::Choose { current, .. }) => Some(std::mem::discriminant(current)),
            _ => None,
        };
        // Clearing a filter can move the same item, or reveal the first item
        // where there was no match. Binding drafts index their own fields.
        let selected = if self.draft().is_some() {
            Some(self.selected)
        } else {
            self.matches.get(self.selected).copied()
        };
        (
            self.center.as_deref().map(std::mem::discriminant),
            choice,
            self.sequence_page().map(sequences::Page::shortcut_target),
            self.transfer_page().map(transfer::Page::shortcut_target),
            self.center_scope(),
            selected,
            self.accepts_text(),
            self.recording(),
        )
    }

    pub(in crate::grid) fn bindings(catalog: Catalog, query: String, scope: Location) -> Self {
        let (rows, records) = catalog.items.into_iter().unzip();
        let mut p = Self::inspection(Kind::Bindings, String::new(), rows);
        p.center = Some(Box::new(Center::List {
            records,
            prefs: catalog.prefs,
            scope,
            search: true,
        }));
        p.insert(&query);
        p.field.select_prefix(&p.query, p.query.len());
        p
    }

    pub(in crate::grid) fn reload_bindings(&mut self, catalog: Catalog) {
        if let Some(previous) = self.previous.as_mut() {
            previous.reload_bindings(catalog);
            return;
        }
        if let Some(Center::List { records, prefs, .. }) = self.center.as_deref_mut() {
            *prefs = catalog.prefs;
            let (rows, next) = catalog.items.into_iter().unzip();
            *records = next;
            self.replace_rows(rows);
        }
    }

    pub(in crate::grid) fn assignment(&self) -> Option<(&Assignment, Location)> {
        let Center::List { records, scope, .. } = self.center.as_deref()? else {
            return None;
        };
        Some((records.get(*self.matches.get(self.selected)?)?, *scope))
    }

    pub(in crate::grid) fn locate(&mut self, origin: Option<&str>, keys: Option<&str>) {
        if (origin.is_some() || keys.is_some())
            && let Some(Center::List { records, .. }) = self.center.as_deref()
            && let Some(row) = self.matches.iter().position(|&i| {
                let source = &records[i];
                origin.is_none_or(|s| source.origin.as_deref() == Some(s))
                    && keys.is_none_or(|s| {
                        source.entry.keys.parse::<Sequence>().ok() == s.parse::<Sequence>().ok()
                    })
            })
        {
            self.selected = row;
            self.reveal = true;
        }
    }

    pub(in crate::grid) fn toggle_search(&mut self) {
        if let Some(Center::List { search, .. }) = self.center.as_deref_mut() {
            *search = !*search;
            if *search {
                self.field.select_prefix(&self.query, self.query.len());
            }
        }
    }

    pub(in crate::grid) fn enabled(&self, op: Op) -> bool {
        if let Some(page) = self.transfer_page() {
            return page.enabled(op);
        }
        if let Some(page) = self.sequence_page() {
            return page.enabled(op, self.selected(), self.selected);
        }
        if let Some(Center::List { prefs, scope, .. }) = self.center.as_deref() {
            match op {
                Op::Global
                | Op::Reset
                | Op::Inspect
                | Op::More
                | Op::Composites
                | Op::Export
                | Op::Import
                | Op::ReviewImports
                | Op::Restore => return true,
                Op::Project => return prefs.project.is_some(),
                Op::Profiles | Op::Vim => return *scope != Location::Session,
                _ => {}
            }
        } else if let Some(review) = self.review() {
            return op == Op::Close
                || op
                    == if review.replacement.is_some() {
                        Op::Replace
                    } else {
                        Op::Confirm
                    };
        } else if self.preference().is_some() {
            return matches!(op, Op::Edit | Op::Close);
        }
        let Some((source, scope)) = self.assignment() else {
            return match op {
                Op::Record | Op::Save | Op::Edit => self.draft().is_some() && !self.recording(),
                Op::Stop => self.recording(),
                Op::Clear => !self.recording() && self.can_clear(),
                Op::Search => matches!(self.center.as_deref(), Some(Center::List { .. })),
                Op::Close => true,
                _ => false,
            };
        };
        match op {
            Op::Provider => source
                .entry
                .command
                .as_deref()
                .and_then(nanobug::plugins::package::command_namespace)
                .is_some(),
            Op::Delete | Op::Toggle => {
                source.index.is_some() && source.layer == Some(scope.layer())
            }
            Op::Unbind => !source.entry.unbind && !source.entry.keys.is_empty(),
            Op::Primary => {
                !source.entry.unbind
                    && !source.entry.keys.is_empty()
                    && source.entry.enabled != Some(false)
            }
            Op::Add => !source.entry.unbind,
            Op::Edit | Op::Close | Op::Search => true,
            _ => false,
        }
    }

    pub(in crate::grid) fn edit_binding(
        &mut self,
        adding: bool,
        owner: Option<String>,
        parameters: Vec<nanobug::commands::Parameter>,
    ) {
        let Some((source, scope)) = self.assignment() else {
            return;
        };
        let mut entry = source.entry.clone();
        if entry.replace_default {
            // Opening the editor on a disabled migrated command allows it to be
            // assigned again. The old row is unchanged until the new key saves.
            entry.unbind = false;
            entry.replace_default = !adding && scope == Location::Global;
        }
        if adding {
            entry.keys.clear();
            entry.primary = false;
            entry.enabled = None;
        }
        let fields = form::Field::schema(parameters, &entry);
        let editor = Center::Edit(Box::new(Draft {
            registration: self.selected().and_then(|row| row.registration.clone()),
            owner,
            source: source.clone(),
            entry,
            adding,
            scope,
            recording: None,
            record_timer: None,
            fields,
            editing: false,
        }));
        let mut next =
            Self::inspection(Kind::Bindings, self.selected().unwrap().id.clone(), vec![]);
        next.center = Some(Box::new(editor));
        let previous = std::mem::replace(self, next);
        self.previous = Some(Box::new(previous));
    }

    pub(in crate::grid) fn draft(&self) -> Option<&Draft> {
        match self.center.as_deref()? {
            Center::Edit(draft) => Some(draft),
            _ => None,
        }
    }

    pub(in crate::grid) fn recording(&self) -> bool {
        self.draft().is_some_and(|d| d.recording.is_some())
    }

    pub(in crate::grid) fn can_diagnose(&self) -> bool {
        matches!(self.center.as_deref(), None | Some(Center::List { .. }))
    }

    pub(in crate::grid) fn cancel_recording(&mut self) -> bool {
        if let Some(Center::Edit(draft)) = self.center.as_deref_mut() {
            draft.record_timer = None;
            return draft.recording.take().is_some();
        }
        false
    }

    pub(in crate::grid) fn record(&mut self, stroke: &Stroke, timer: gpui::Task<()>) -> bool {
        let Some(Center::Edit(draft)) = self.center.as_deref_mut() else {
            return false;
        };
        let Some(captured) = draft.recording.as_mut() else {
            return false;
        };
        let value = if captured.is_empty() {
            stroke.to_string()
        } else {
            format!("{captured} {stroke}")
        };
        if value.parse::<Sequence>().is_err() {
            return false;
        }
        *captured = value;
        draft.record_timer = Some(timer);
        true
    }

    pub(in crate::grid) fn toggle_record(&mut self, start: bool) {
        let Some(Center::Edit(draft)) = self.center.as_deref_mut() else {
            return;
        };
        draft.record_timer = None;
        if start {
            draft.recording = Some(String::new());
        } else if let Some(recorded) = draft.recording.take().filter(|s| !s.is_empty()) {
            draft.entry.keys = recorded;
        }
    }
}

pub(in crate::grid) fn action(op: Op) -> Value {
    serde_json::json!({"action":op})
}
