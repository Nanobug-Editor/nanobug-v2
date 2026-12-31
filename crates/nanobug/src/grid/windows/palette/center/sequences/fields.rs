//! The summary and its subsections edit one draft. Closing a subsection never publishes it.
use super::*;

#[derive(Clone)]
pub(super) enum Section {
    Summary,
    Input(usize),
    Step(usize),
    Output(String),
}

#[derive(Clone)]
pub(super) enum Field {
    Id,
    Name,
    Rollback,
    Section(Section),
    Add,
    InputName,
    Kind,
    Required,
    Default,
    Command,
    Result,
    When,
    Optional,
    Independent,
    OutputName,
    Operand(ValueField),
}

#[derive(Clone)]
pub(super) enum Edit {
    Text,
    Schema,
    Literal,
    Reference,
}

fn state(on: bool) -> &'static str {
    text(if on {
        "key_center.on"
    } else {
        "key_center.off"
    })
}

fn type_label(kind: &Type) -> String {
    if kind.is_sensitive() {
        return text("composites.sensitive").into();
    }
    serde_json::to_string(kind)
        .unwrap_or_default()
        .trim_matches('"')
        .into()
}

impl Draft {
    pub(super) fn title(&self) -> String {
        match &self.section {
            Section::Summary => text("composites.editor").into(),
            Section::Step(i) => format!(
                "{} {}   ·   {}",
                text("composites.step"),
                i + 1,
                self.item.steps[*i].command
            ),
            Section::Input(i) => format!(
                "{}   ·   {}",
                text("composites.input"),
                self.item.inputs[*i].name
            ),
            Section::Output(name) => format!("{}   ·   {name}", text("composites.output")),
        }
    }

    pub(super) fn enabled(&self, op: Op, cursor: usize) -> bool {
        let field = &self.fields[cursor];
        match op {
            Op::Save | Op::Edit => true,
            Op::Input | Op::Output | Op::Add => matches!(self.section, Section::Summary),
            Op::Delete => matches!(field, Field::Section(_)),
            Op::MoveUp | Op::MoveDown => match field {
                Field::Section(Section::Step(i)) => {
                    if op == Op::MoveUp {
                        *i > 0
                    } else {
                        *i + 1 < self.item.steps.len()
                    }
                }
                Field::Section(Section::Input(i)) => {
                    if op == Op::MoveUp {
                        *i > 0
                    } else {
                        *i + 1 < self.item.inputs.len()
                    }
                }
                _ => false,
            },
            Op::Clear => matches!(
                field,
                Field::Default | Field::Operand(_) | Field::When | Field::Result
            ),
            _ => false,
        }
    }

    pub(super) fn rows(&mut self) -> Vec<Row> {
        let item = &self.item;
        let mut fields = Vec::new();
        let mut rows = Vec::new();
        let mut add = |field, caption: String, value: String| {
            fields.push(field);
            rows.push(row(caption, value));
        };
        match &self.section {
            Section::Summary => {
                add(Field::Id, "ID".into(), item.id.clone());
                add(
                    Field::Name,
                    text("composites.name").into(),
                    item.name.clone(),
                );
                add(
                    Field::Rollback,
                    text("composites.rollback").into(),
                    state(item.rollback).into(),
                );
                for (i, input) in item.inputs.iter().enumerate() {
                    let kind = type_label(&input.kind);
                    let default = input
                        .default
                        .as_ref()
                        .map(|v| format!(" = {v}"))
                        .unwrap_or_default();
                    let required = if input.required { " *" } else { "" };
                    add(
                        Field::Section(Section::Input(i)),
                        format!("{} {}", text("composites.input"), i + 1),
                        format!("{} · {kind}{required}{default}", input.name),
                    );
                }
                for (i, step) in item.steps.iter().enumerate() {
                    let name = step
                        .name
                        .as_deref()
                        .map(|n| format!("  →  {n}"))
                        .unwrap_or_default();
                    let when = step
                        .when
                        .as_deref()
                        .map(|s| format!("  ·  {s}"))
                        .unwrap_or_default();
                    let optional = if step.optional { " ?" } else { "" };
                    add(
                        Field::Section(Section::Step(i)),
                        format!("{} {}", text("composites.step"), i + 1),
                        format!("{}{optional}{name}{when}", step.command),
                    );
                }
                for (k, operand) in &item.output {
                    add(
                        Field::Section(Section::Output(k.clone())),
                        text("composites.output").into(),
                        format!("{k}  ←  {}", super::operands::label(operand)),
                    );
                }
                add(Field::Add, text("composites.add_step").into(), "＋".into());
            }
            Section::Input(i) => {
                let input = &item.inputs[*i];
                add(
                    Field::InputName,
                    text("composites.name").into(),
                    input.name.clone(),
                );
                add(
                    Field::Kind,
                    text("composites.type").into(),
                    type_label(&input.kind),
                );
                add(
                    Field::Required,
                    text("composites.required").into(),
                    state(input.required).into(),
                );
                if !input.kind.is_sensitive() {
                    add(
                        Field::Default,
                        text("key_center.default").into(),
                        input
                            .default
                            .as_ref()
                            .map_or_else(|| text("key_center.unset").into(), Value::to_string),
                    );
                }
            }
            Section::Step(i) => {
                let step = &item.steps[*i];
                add(
                    Field::Command,
                    text("composites.command").into(),
                    step.command.clone(),
                );
                add(
                    Field::Result,
                    text("composites.result").into(),
                    step.name.clone().unwrap_or_default(),
                );
                add(
                    Field::When,
                    text("key_center.when_short").into(),
                    step.when.clone().unwrap_or_default(),
                );
                add(
                    Field::Optional,
                    text("composites.optional").into(),
                    state(step.optional).into(),
                );
                add(
                    Field::Independent,
                    text("composites.independent").into(),
                    state(step.independent).into(),
                );
                if let Some((params, _)) = self.schemas.get(&step.command) {
                    for param in params {
                        let name = format!("{} · {}", text("key_center.arg"), param.name);
                        self.operand_rows(&mut add, name, ValueField::argument(*i, param));
                    }
                }
            }
            Section::Output(name) => {
                add(
                    Field::OutputName,
                    text("composites.name").into(),
                    name.clone(),
                );
                self.operand_rows(
                    &mut add,
                    text("key_center.value").into(),
                    ValueField::output(name),
                );
            }
        }
        self.fields = fields;
        rows
    }

    fn apply(&mut self, field: &Field, edit: &Edit, value: &str) -> Result<(), &'static str> {
        let raw = value.trim();
        let name = || {
            if raw.is_empty() || raw.contains('.') {
                Err("invalid_parameter_name")
            } else {
                Ok(raw.to_owned())
            }
        };
        match (&self.section, field) {
            (_, Field::Id) => {
                self.item.id = if raw.starts_with("user.") {
                    raw.into()
                } else {
                    format!("user.{raw}")
                }
            }
            (_, Field::Name) => self.item.name = raw.into(),
            (Section::Input(i), Field::InputName) => self.item.inputs[*i].name = name()?,
            (Section::Input(i), Field::Kind) => {
                let kind = serde_json::from_str(raw).map_err(|_| "invalid_parameter")?;
                self.set_kind(*i, kind);
            }
            (Section::Input(i), Field::Default) => {
                let input = &mut self.item.inputs[*i];
                input.default = Some(super::operands::literal(value, Some(&input.kind))?);
                input.required = false;
            }
            (Section::Step(i), Field::Result) => {
                self.item.steps[*i].name = (!raw.is_empty()).then(|| raw.into())
            }
            (Section::Step(i), Field::When) => {
                self.item.steps[*i].when = (!raw.is_empty()).then(|| raw.into())
            }
            (Section::Output(old), Field::OutputName) => {
                let key = name()?;
                if key != *old && self.item.output.contains_key(&key) {
                    return Err("duplicate_parameter");
                }
                let value = self.item.output.remove(old).unwrap();
                self.item.output.insert(key.clone(), value);
                self.section = Section::Output(key);
            }
            (_, Field::Operand(target)) => target.apply(&mut self.item, edit, value)?,
            _ => return Err("invalid_parameter"),
        }
        Ok(())
    }

    pub(super) fn set_kind(&mut self, i: usize, kind: Type) {
        let field = &mut self.item.inputs[i];
        if field.kind != kind {
            field.kind = kind;
            field.default = None;
            field.risks.clear();
        }
    }

    fn remove_or_move(&mut self, cursor: usize, op: Op) -> usize {
        let shift = if op == Op::MoveUp { -1 } else { 1 };
        let remove = op == Op::Delete;
        match &self.fields[cursor] {
            Field::Section(Section::Step(i)) => {
                if remove {
                    self.item.steps.remove(*i);
                } else {
                    self.item.steps.swap(*i, i.saturating_add_signed(shift));
                }
            }
            Field::Section(Section::Input(i)) => {
                if remove {
                    self.item.inputs.remove(*i);
                } else {
                    self.item.inputs.swap(*i, i.saturating_add_signed(shift));
                }
            }
            Field::Section(Section::Output(name)) => {
                self.item.output.remove(name);
            }
            _ => return cursor,
        }
        if remove {
            cursor
        } else {
            cursor.saturating_add_signed(shift)
        }
    }
}

impl Palette {
    pub(super) fn edit_sequence_field(&mut self, edit: Edit, value: String) {
        self.sequence_draft_mut().unwrap().editing = Some(edit);
        self.query = value;
        self.field = Default::default();
        self.field.select_prefix(&self.query, self.query.len());
        self.reveal = true;
    }

    pub(in crate::grid::windows::palette::center) fn finish_sequence_field(
        &mut self,
        cancel: bool,
    ) -> Result<(), &'static str> {
        if !self.editing_field() {
            return Ok(());
        }
        let selected = self.selected;
        let value = self.query.clone();
        let draft = self.sequence_draft_mut().unwrap();
        if !cancel {
            let field = draft.fields[selected].clone();
            let edit = draft.editing.clone().unwrap();
            draft
                .apply(&field, &edit, &value)
                .map_err(|_| "key_center.invalid_arg")?;
        }
        draft.editing = None;
        self.query.clear();
        self.field = Default::default();
        self.composition.clear();
        self.refresh_draft(selected);
        Ok(())
    }

    pub(in crate::grid) fn leave_sequence_section(&mut self) -> bool {
        let Some(draft) = self.sequence_draft_mut() else {
            return false;
        };
        if matches!(draft.section, Section::Summary) {
            return false;
        }
        let cursor = draft.summary_cursor;
        draft.section = Section::Summary;
        self.refresh_draft(cursor);
        true
    }

    pub(super) fn edit_draft(&mut self, op: Op) -> Result<Intent, &'static str> {
        let cursor = self.selected;
        let draft = self.sequence_draft_mut().unwrap();
        let field = draft.fields[cursor].clone();
        match op {
            Op::Save => return Ok(Intent::Save),
            Op::Input => {
                let index = draft.item.inputs.len();
                draft.item.inputs.push(Parameter::new("", Type::String));
                draft.section = Section::Input(index);
                draft.summary_cursor = 3 + index;
                self.refresh_draft(0);
                self.edit_sequence_field(Edit::Text, String::new());
            }
            Op::Output => {
                let key = (1..)
                    .map(|i| format!("out_{i}"))
                    .find(|name| !draft.item.output.contains_key(name))
                    .unwrap();
                draft.item.output.insert(
                    key.clone(),
                    Operand::Value {
                        value: Value::String(String::new()),
                    },
                );
                draft.section = Section::Output(key.clone());
                draft.summary_cursor = 3 + draft.item.inputs.len() + draft.item.steps.len();
                self.refresh_draft(0);
                self.edit_sequence_field(Edit::Text, key);
            }
            Op::Add => return Ok(Intent::Choose),
            Op::Delete | Op::MoveUp | Op::MoveDown => {
                let index = draft.remove_or_move(cursor, op);
                self.refresh_draft(index);
            }
            Op::Clear => {
                match (&draft.section, &field) {
                    (Section::Input(i), Field::Default) => draft.item.inputs[*i].default = None,
                    (Section::Step(i), Field::Result) => draft.item.steps[*i].name = None,
                    (Section::Step(i), Field::When) => draft.item.steps[*i].when = None,
                    (_, Field::Operand(target)) => target.set(&mut draft.item, None),
                    _ => {}
                }
                self.refresh_draft(cursor);
            }
            Op::Edit => match field {
                Field::Section(section) => {
                    draft.section = section;
                    draft.summary_cursor = cursor;
                    self.refresh_draft(0);
                }
                Field::Add | Field::Command => return Ok(Intent::Choose),
                Field::Id if draft.original.is_some() => {}
                Field::Rollback => {
                    draft.item.rollback = !draft.item.rollback;
                    self.refresh_draft(cursor);
                }
                Field::Kind => self.choose_input_type(),
                Field::Operand(target) => self.pick_operand(target),
                Field::Required | Field::Default => {
                    let Section::Input(i) = draft.section else {
                        unreachable!()
                    };
                    let input = &mut draft.item.inputs[i];
                    if matches!(field, Field::Required) {
                        input.required = !input.required;
                        if input.required {
                            input.default = None;
                        }
                        self.refresh_draft(cursor);
                    } else if input.kind == Type::Bool {
                        input.default = match input.default.as_ref().and_then(Value::as_bool) {
                            None => Some(false.into()),
                            Some(false) => Some(true.into()),
                            Some(true) => None,
                        };
                        input.required = false;
                        self.refresh_draft(cursor);
                    } else {
                        let value =
                            super::operands::editable(input.default.as_ref(), Some(&input.kind));
                        self.edit_sequence_field(Edit::Text, value);
                    }
                }
                Field::Optional | Field::Independent => {
                    let Section::Step(i) = draft.section else {
                        unreachable!()
                    };
                    let step = &mut draft.item.steps[i];
                    if matches!(field, Field::Optional) {
                        step.optional = !step.optional;
                    } else {
                        step.independent = !step.independent;
                    }
                    self.refresh_draft(cursor);
                }
                _ => self.edit_sequence_field(Edit::Text, self.rows[cursor].title.clone()),
            },
            _ => {}
        }
        Ok(Intent::None)
    }
}
