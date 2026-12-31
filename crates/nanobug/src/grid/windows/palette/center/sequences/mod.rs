//! The editor keeps command drafts separate from the active bindings and registrations.
mod fields;
mod operands;
mod view;
use super::{Center, Kind, Location, Op, Palette, Row};
use crate::grid::keymap::{Removal, Resolution};
use fields::{Edit, Field, Section};
use nanobug::commands::{Parameter, Type, composites::Operand};
use operands::{ValueChoice, ValueField};
use serde_json::Value;
use std::collections::BTreeMap;
pub(in crate::grid) type Schemas = BTreeMap<String, (Vec<Parameter>, Type)>;
use nanobug::{
    commands::{
        Registration,
        composites::{Composite, Step},
    },
    i18n::text,
};

pub(in crate::grid) struct Library {
    pub scope: Location,
    pub project: bool,
    pub rows: Vec<Row>,
    pub source: String,
}

pub(in crate::grid) struct EditSource {
    pub scope: Location,
    pub owner: String,
    pub generation: u64,
    pub registrations: Vec<(String, Registration)>,
}

pub(in crate::grid) struct Draft {
    pub item: Composite,
    pub original: Option<String>,
    pub generation: u64,
    pub owner: String,
    pub registrations: Vec<(String, Registration)>,
    fields: Vec<Field>,
    editing: Option<Edit>,
    schemas: Schemas,
    section: Section,
    summary_cursor: usize,
}

enum Screen {
    List { project: bool },
    Draft(Box<Draft>),
    Commands,
    Options(Vec<ValueChoice>),
    Review(Removal),
    Replacements,
}

pub(in crate::grid::windows::palette) struct Page {
    pub(super) scope: Location,
    screen: Screen,
    search: bool,
}

pub(in crate::grid) enum Intent {
    None,
    Open(String),
    Choose,
    Save,
    Bind(String),
    Review(String),
    Remove(Removal, Resolution),
}

impl Page {
    pub(super) fn shortcut_target(&self) -> impl PartialEq + use<> {
        let review = match &self.screen {
            Screen::Review(plan) => Some((plan.id.clone(), plan.generation, plan.fingerprint)),
            _ => None,
        };
        // A section can open at the same row. Deleting a step, input or
        // output can also leave the cursor on a different item at that row.
        let draft = match &self.screen {
            Screen::Draft(draft) => Some((
                std::mem::discriminant(&draft.section),
                draft.summary_cursor,
                draft.fields.len(),
            )),
            _ => None,
        };
        (std::mem::discriminant(&self.screen), review, draft)
    }

    pub(in crate::grid::windows::palette) fn leave_list_search(&mut self) {
        if matches!(self.screen, Screen::List { .. }) {
            self.search = false;
        }
    }

    pub(super) fn accepts_text(&self) -> bool {
        self.search || self.editing()
    }

    pub(super) fn editing(&self) -> bool {
        matches!(&self.screen, Screen::Draft(d) if d.editing.is_some())
    }

    pub(super) fn enabled(&self, op: Op, row: Option<&Row>, cursor: usize) -> bool {
        if op == Op::Close {
            return true;
        }
        match &self.screen {
            Screen::List { project } => match op {
                Op::Global | Op::Search | Op::New | Op::More => true,
                Op::Local => *project && self.scope == Location::Global && row.is_some(),
                Op::Promote => self.scope == Location::Project && row.is_some(),
                Op::Copy | Op::Delete => row.is_some(),
                Op::Project => *project,
                Op::Bind | Op::Execute => row.is_some_and(|r| r.registration.is_some()),
                Op::Edit => row.is_some(),
                _ => false,
            },
            Screen::Review(plan) => {
                matches!(op, Op::Edit | Op::Confirm)
                    || !plan.references.is_empty()
                        && (op == Op::Unbind || op == Op::Replace && !plan.replacements.is_empty())
            }
            Screen::Commands | Screen::Replacements | Screen::Options(_) => {
                op == Op::Edit && row.is_some()
            }
            Screen::Draft(draft) => draft.enabled(op, cursor),
        }
    }
}

pub(in crate::grid) fn row(id: impl Into<String>, title: impl Into<String>) -> Row {
    Row {
        id: id.into(),
        title: title.into(),
        disabled: None,
        keys: vec![],
        args: serde_json::Value::Null,
        target: None,
        registration: None,
    }
}

impl Palette {
    pub(super) fn sequence_page(&self) -> Option<&Page> {
        match self.center.as_deref()? {
            Center::Sequences(page) => Some(page),
            _ => None,
        }
    }

    pub(in crate::grid) fn in_sequences(&self) -> bool {
        self.sequence_page().is_some()
    }

    pub(in crate::grid) fn sequence_draft(&self) -> Option<&Draft> {
        match &self.sequence_page()?.screen {
            Screen::Draft(draft) => Some(draft),
            _ => None,
        }
    }

    fn sequence_draft_mut(&mut self) -> Option<&mut Draft> {
        if let Some(Center::Sequences(page)) = self.center.as_deref_mut()
            && let Screen::Draft(draft) = &mut page.screen
        {
            return Some(draft);
        }
        None
    }

    fn push_sequence(&mut self, scope: Location, header: String, rows: Vec<Row>, screen: Screen) {
        let search = matches!(
            screen,
            Screen::Commands | Screen::Options(_) | Screen::Replacements
        );
        let mut next = Self::inspection(Kind::Bindings, header, rows);
        next.center = Some(Box::new(Center::Sequences(Box::new(Page {
            scope,
            screen,
            search,
        }))));
        let previous = std::mem::replace(self, next);
        self.previous = Some(Box::new(previous));
    }

    pub(in crate::grid) fn show_sequences(&mut self, library: Library, selected: Option<&str>) {
        let scope = library.scope;
        if matches!(
            self.sequence_page().map(|p| &p.screen),
            Some(Screen::List { .. })
        ) {
            self.back();
        }
        self.push_sequence(
            scope,
            library.source,
            library.rows,
            Screen::List {
                project: library.project,
            },
        );
        if let Some(id) = selected {
            self.selected = self
                .rows
                .iter()
                .position(|r| r.id == id)
                .unwrap_or_default();
        }
    }

    pub(in crate::grid) fn refresh_library(&mut self, library: Library) {
        if let Some(Center::Sequences(page)) = self.center.as_deref_mut()
            && let Screen::List { project } = &mut page.screen
        {
            *project = library.project;
            self.header = library.source;
            self.replace_rows(library.rows);
        } else if let Some(prev) = self.previous.as_mut() {
            prev.refresh_library(library);
        }
    }

    pub(in crate::grid) fn begin_sequence(
        &mut self,
        source: EditSource,
        command: Option<Composite>,
        schemas: Schemas,
        copy: Option<Op>,
    ) {
        let EditSource {
            scope,
            owner,
            generation,
            registrations,
        } = source;
        let original = command
            .as_ref()
            .filter(|_| copy.is_none())
            .map(|item| item.id.clone());
        let mut draft = Draft {
            item: command.unwrap_or_else(|| Composite {
                import_review: None,
                id: String::new(),
                name: String::new(),
                inputs: vec![],
                steps: vec![],
                rollback: false,
                output: Default::default(),
            }),
            original,
            generation,
            owner,
            registrations,
            fields: vec![],
            editing: None,
            schemas,
            section: Section::Summary,
            summary_cursor: 0,
        };
        let new = draft.original.is_none();
        let initial = match copy {
            Some(Op::Copy) => format!("{}_copy", draft.item.id),
            Some(Op::Local) => draft.item.id.clone(),
            _ => String::new(),
        };
        let rows = draft.rows();
        self.push_sequence(
            scope,
            text("composites.editor").into(),
            rows,
            Screen::Draft(Box::new(draft)),
        );
        if new {
            self.edit_sequence_field(Edit::Text, initial);
        }
    }

    pub(in crate::grid) fn review_sequence(&mut self, plan: Removal) {
        let rows = plan
            .references
            .iter()
            .map(|(location, id)| row(id, location))
            .chain(plan.inherited.iter().map(|(location, id)| {
                row(id, format!("{} · {location}", text("composites.inherited")))
            }))
            .collect();
        let heading = format!("{}  ·  {}", text("composites.removal"), plan.id);
        self.push_sequence(
            self.center_scope().unwrap(),
            heading,
            rows,
            Screen::Review(plan),
        );
    }

    pub(in crate::grid) fn sequence_menu(&mut self) {
        let choices = [
            Op::Bind,
            Op::Execute,
            Op::Copy,
            Op::Local,
            Op::Promote,
            Op::Delete,
            Op::Global,
            Op::Project,
        ]
        .into_iter()
        .filter(|op| self.enabled(*op))
        .map(super::Choice::Action)
        .collect();
        self.action_menu(choices);
    }

    pub(in crate::grid) fn pick_command(&mut self, rows: Vec<Row>) {
        self.push_sequence(
            self.center_scope().unwrap(),
            text("composites.choose").into(),
            rows,
            Screen::Commands,
        );
    }

    fn refresh_draft(&mut self, selected: usize) {
        let Some(draft) = self.sequence_draft_mut() else {
            return;
        };
        let title = draft.title();
        self.rows = draft.rows();
        self.header = title;
        self.matches = (0..self.rows.len()).collect();
        self.selected = selected.min(self.rows.len().saturating_sub(1));
        self.reveal = true;
    }

    pub(in crate::grid) fn sequence_intent(&mut self, op: Op) -> Result<Intent, &'static str> {
        if !self.enabled(op) {
            return Ok(Intent::None);
        }
        if self.editing_field() {
            self.finish_sequence_field(false)?;
            if op == Op::Edit {
                return Ok(Intent::None);
            }
        }
        let Some(page) = self.sequence_page() else {
            return Ok(Intent::None);
        };
        match &page.screen {
            Screen::List { .. } => match op {
                Op::Search => {
                    if let Some(Center::Sequences(page)) = self.center.as_deref_mut() {
                        page.search = !page.search;
                        if page.search {
                            self.field.select_prefix(&self.query, self.query.len());
                        }
                    }
                    Ok(Intent::None)
                }
                Op::Delete => Ok(Intent::Review(self.selected().unwrap().id.clone())),
                Op::Bind => Ok(Intent::Bind(self.selected().unwrap().id.clone())),
                Op::Edit => Ok(Intent::Open(self.selected().unwrap().id.clone())),
                _ => Ok(Intent::None),
            },
            Screen::Review(plan) => {
                if matches!(op, Op::Confirm | Op::Unbind) {
                    return Ok(Intent::Remove(
                        plan.clone(),
                        if op == Op::Confirm {
                            Resolution::Keep
                        } else {
                            Resolution::Unbind
                        },
                    ));
                }
                if op == Op::Replace {
                    let rows = plan
                        .replacements
                        .iter()
                        .map(|(id, title)| row(id, title))
                        .collect();
                    self.push_sequence(
                        page.scope,
                        text("composites.replacement").into(),
                        rows,
                        Screen::Replacements,
                    );
                } else {
                    self.back();
                }
                Ok(Intent::None)
            }
            Screen::Replacements => {
                let id = self.selected().unwrap().id.clone();
                self.back();
                let Screen::Review(plan) = &self.sequence_page().unwrap().screen else {
                    unreachable!()
                };
                Ok(Intent::Remove(plan.clone(), Resolution::Replace(id)))
            }
            Screen::Draft(_) => self.edit_draft(op),
            Screen::Options(options) => {
                let Some(index) = self.matches.get(self.selected) else {
                    return Ok(Intent::None);
                };
                let option = options[*index].clone();
                self.back();
                self.choose_value(option)?;
                Ok(Intent::None)
            }
            Screen::Commands => {
                let Some(row) = self.selected() else {
                    return Ok(Intent::None);
                };
                let command = row.id.clone();
                let stamp = row.registration.clone();
                self.back();
                let draft = self.sequence_draft_mut().unwrap();
                if let Some(stamp) = stamp {
                    draft.registrations.push((command.clone(), stamp));
                }
                if let Section::Step(index) = draft.section {
                    let step = &mut draft.item.steps[index];
                    if step.command != command {
                        step.command = command;
                        step.args.clear();
                    }
                } else {
                    let index = draft.item.steps.len();
                    draft.item.steps.push(Step {
                        command,
                        name: None,
                        when: None,
                        optional: false,
                        independent: false,
                        args: Default::default(),
                    });
                    draft.section = Section::Step(index);
                    draft.summary_cursor = draft.item.inputs.len() + 3 + index;
                }
                self.refresh_draft(0);
                Ok(Intent::None)
            }
        }
    }
}
