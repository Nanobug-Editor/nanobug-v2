//! Offer only earlier results. The compiler rechecks the complete graph on save.
use super::*;
use nanobug::commands::composites::compatible;

#[derive(Clone)]
pub(super) enum ValueChoice {
    Type(Type),
    Schema,
    Literal,
    Reference,
    From(String),
    Constant(Value),
    Clear,
}

#[derive(Clone)]
pub(super) struct ValueField {
    step: Option<usize>,
    name: String,
    expected: Option<Type>,
    fallback: bool,
}

fn plain(kind: Option<&Type>) -> bool {
    matches!(kind, Some(Type::String | Type::Choice(_)))
}

pub(super) fn editable(value: Option<&Value>, kind: Option<&Type>) -> String {
    match value {
        Some(Value::String(s)) if plain(kind) => s.clone(),
        Some(v) => v.to_string(),
        None => String::new(),
    }
}

pub(super) fn literal(value: &str, kind: Option<&Type>) -> Result<Value, &'static str> {
    let value = if plain(kind) {
        Value::String(value.into())
    } else {
        serde_json::from_str::<Value>(value).map_err(|_| "invalid_parameter")?
    };
    if kind.is_some_and(|ty| ty.is_sensitive() || !ty.accepts(&value)) || value.is_null() {
        return Err("invalid_parameter");
    }
    Ok(value)
}

pub(super) fn label(operand: &Operand) -> String {
    match operand {
        Operand::Value { value } => value.to_string(),
        Operand::Reference { from, fallback } => {
            if let Some(fallback) = fallback {
                format!("{from}  ??  {}", label(fallback))
            } else {
                from.clone()
            }
        }
    }
}

impl ValueField {
    pub(super) fn argument(i: usize, param: &Parameter) -> Self {
        Self {
            step: Some(i),
            name: param.name.clone(),
            expected: Some(param.kind.clone()),
            fallback: false,
        }
    }

    pub(super) fn output(name: &str) -> Self {
        Self {
            step: None,
            name: name.into(),
            expected: None,
            fallback: false,
        }
    }

    fn get<'a>(&self, item: &'a Composite) -> Option<&'a Operand> {
        let source = if let Some(index) = self.step {
            &item.steps[index].args
        } else {
            &item.output
        };
        let op = source.get(&self.name)?;
        if !self.fallback {
            return Some(op);
        }
        match op {
            Operand::Reference { fallback, .. } => fallback.as_deref(),
            _ => None,
        }
    }

    pub(super) fn set(&self, item: &mut Composite, value: Option<Operand>) {
        let source = if let Some(index) = self.step {
            &mut item.steps[index].args
        } else {
            &mut item.output
        };
        if self.fallback {
            if let Some(Operand::Reference { fallback, .. }) = source.get_mut(&self.name) {
                *fallback = value.map(Box::new);
            }
        } else if let Some(value) = value {
            source.insert(self.name.clone(), value);
        } else if self.step.is_some() {
            source.remove(&self.name);
        } else {
            source.insert(
                self.name.clone(),
                Operand::Value {
                    value: Value::String(String::new()),
                },
            );
        }
    }

    pub(super) fn apply(
        &self,
        item: &mut Composite,
        edit: &Edit,
        raw: &str,
    ) -> Result<(), &'static str> {
        let next = if matches!(edit, Edit::Reference) {
            Operand::Reference {
                from: raw.trim().to_owned(),
                fallback: None,
            }
        } else {
            Operand::Value {
                value: literal(raw, self.expected.as_ref())?,
            }
        };
        self.set(item, Some(next));
        Ok(())
    }
}

fn expand(path: String, ty: &Type, out: &mut Vec<(String, Type)>) {
    out.push((path.clone(), ty.clone()));
    if let Type::Object(fields) = ty {
        for field in fields {
            expand(format!("{path}.{}", field.name), &field.kind, out);
        }
    }
}

impl Draft {
    fn references(&self, stop: Option<usize>) -> Vec<(String, Type)> {
        let mut choices = Vec::new();
        for input in &self.item.inputs {
            expand(format!("input.{}", input.name), &input.kind, &mut choices);
        }
        for step in self.item.steps.iter().take(stop.unwrap_or(usize::MAX)) {
            if let Some(name) = &step.name
                && let Some((_, ty)) = self.schemas.get(&step.command)
            {
                expand(format!("steps.{name}"), ty, &mut choices);
            }
        }
        choices
    }

    pub(super) fn operand_rows(
        &self,
        add: &mut impl FnMut(Field, String, String),
        name: String,
        mut target: ValueField,
    ) {
        let value = target.get(&self.item);
        let secret = target.expected.as_ref().is_some_and(Type::is_sensitive);
        let default = if secret {
            "key_center.secret"
        } else {
            "key_center.ask"
        };
        let summary = match value {
            None => target
                .step
                .and_then(|i| self.schemas.get(&self.item.steps[i].command))
                .and_then(|(params, _)| params.iter().find(|p| p.name == target.name))
                .filter(|p| !p.kind.is_sensitive())
                .and_then(|p| {
                    p.default
                        .as_ref()
                        .map(|v| format!("{} · {v}", text("key_center.default")))
                        .or_else(|| (!p.required).then(|| text("key_center.unset").into()))
                })
                .unwrap_or_else(|| text(default).into()),
            Some(Operand::Reference { from, .. }) => from.clone(),
            Some(v) => label(v),
        };
        add(Field::Operand(target.clone()), name, summary);
        if let Some(Operand::Reference { from, fallback }) = value {
            target.expected = self
                .references(target.step)
                .into_iter()
                .find(|(path, _)| path == from)
                .map(|(_, ty)| ty)
                .or(target.expected);
            target.fallback = true;
            add(
                Field::Operand(target),
                text("composites.fallback").into(),
                fallback
                    .as_deref()
                    .map_or_else(|| text("key_center.unset").into(), label),
            );
        }
    }
}

impl Palette {
    fn options(&mut self, caption: &'static str, items: Vec<(ValueChoice, Row)>) {
        let (choices, rows) = items.into_iter().unzip();
        self.push_sequence(
            self.center_scope().unwrap(),
            text(caption).into(),
            rows,
            Screen::Options(choices),
        );
    }

    pub(super) fn choose_input_type(&mut self) {
        let mut items = vec![];
        for (name, ty) in [
            ("string", Type::String),
            ("bool", Type::Bool),
            ("integer", Type::Integer),
            ("unsigned", Type::Unsigned),
            ("number", Type::Number),
            ("json", Type::Json),
        ] {
            let caption = text(match ty {
                Type::String => "composites.string",
                Type::Bool => "composites.boolean",
                Type::Integer => "composites.integer",
                Type::Unsigned => "composites.unsigned",
                Type::Number => "composites.number",
                _ => "composites.json",
            });
            items.push((ValueChoice::Type(ty), row(name, caption)));
        }
        items.push((ValueChoice::Schema, row("JSON", text("composites.schema"))));
        self.options("composites.type", items);
    }

    pub(super) fn pick_operand(&mut self, target: ValueField) {
        let draft = self.sequence_draft().unwrap();
        let mut items = Vec::new();
        for (path, kind) in draft.references(target.step) {
            if !target
                .expected
                .as_ref()
                .is_none_or(|ty| compatible(&kind, ty))
            {
                continue;
            }
            let caption = text(if path.starts_with("input.") {
                "composites.input"
            } else {
                "composites.result"
            });
            items.push((ValueChoice::From(path.clone()), row(path, caption)));
        }
        let label = text("composites.constant");
        match target.expected.as_ref() {
            Some(Type::Bool) => {
                for b in [false, true] {
                    items.push((
                        ValueChoice::Constant(Value::Bool(b)),
                        row(b.to_string(), label),
                    ));
                }
            }
            Some(Type::Choice(choices)) => {
                for choice in choices {
                    items.push((
                        ValueChoice::Constant(Value::String(choice.clone())),
                        row(choice, label),
                    ));
                }
            }
            Some(ty) if ty.is_sensitive() => {}
            _ => {
                let hint = if plain(target.expected.as_ref()) {
                    text("composites.string")
                } else {
                    "JSON"
                };
                items.push((ValueChoice::Literal, row(hint, label)));
            }
        }
        items.push((
            ValueChoice::Reference,
            row("input.* / steps.*", text("composites.reference")),
        ));
        if target.get(&draft.item).is_some() && (target.step.is_some() || target.fallback) {
            items.push((ValueChoice::Clear, row("—", text("key_center.unset"))));
        }
        self.options(
            if target.fallback {
                "composites.fallback"
            } else {
                "composites.value"
            },
            items,
        );
    }

    pub(super) fn choose_value(&mut self, choice: ValueChoice) -> Result<(), &'static str> {
        let cursor = self.selected;
        let draft = self.sequence_draft_mut().unwrap();
        match (&draft.fields[cursor], choice) {
            (Field::Kind, ValueChoice::Type(kind)) => {
                let Section::Input(i) = draft.section else {
                    unreachable!()
                };
                draft.set_kind(i, kind);
            }
            (Field::Kind, ValueChoice::Schema) => {
                let Section::Input(i) = draft.section else {
                    unreachable!()
                };
                let value = serde_json::to_string(&draft.item.inputs[i].kind).unwrap_or_default();
                self.edit_sequence_field(Edit::Schema, value);
                return Ok(());
            }
            (Field::Operand(target), choice) => {
                let current = target.get(&draft.item);
                let next = match choice {
                    ValueChoice::From(from) => Some(Operand::Reference {
                        from,
                        fallback: None,
                    }),
                    ValueChoice::Constant(value) => Some(Operand::Value { value }),
                    ValueChoice::Clear => None,
                    ValueChoice::Reference => {
                        let value = match current {
                            Some(Operand::Reference { from, .. }) => from.clone(),
                            _ => String::new(),
                        };
                        self.edit_sequence_field(Edit::Reference, value);
                        return Ok(());
                    }
                    ValueChoice::Literal => {
                        let value = match current {
                            Some(Operand::Value { value }) => Some(value),
                            _ => None,
                        };
                        let value = editable(value, target.expected.as_ref());
                        self.edit_sequence_field(Edit::Literal, value);
                        return Ok(());
                    }
                    _ => return Err("invalid_parameter"),
                };
                target.set(&mut draft.item, next);
            }
            _ => return Err("invalid_parameter"),
        }
        self.refresh_draft(cursor);
        Ok(())
    }
}
