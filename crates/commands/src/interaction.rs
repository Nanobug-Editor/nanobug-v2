//! A confirmation belongs to one workspace and one semantic operation. It is never deserialized.
use crate::{
    CommandResult, Completion, Definition, Execution, Failure, Host, Invocation, Owner, Registry,
    Review, Target, Ui,
};
use serde_json::Value;
use std::{collections::VecDeque, sync::Arc};

pub(crate) fn remove_captions(fields: &[crate::Parameter], args: &mut Value) {
    fn descend(kind: &crate::Type, value: &mut Value) {
        match kind {
            crate::Type::Object(fields) => remove_captions(fields, value),
            crate::Type::List(inner) => {
                if let Some(items) = value.as_array_mut() {
                    for item in items {
                        descend(inner, item);
                    }
                }
            }
            _ => {}
        }
    }
    if let Some(values) = args.as_object_mut() {
        for field in fields {
            if field.display_only {
                values.remove(&field.name);
            } else if let Some(value) = values.get_mut(&field.name) {
                descend(&field.kind, value);
            }
        }
    }
}

#[derive(PartialEq)]
pub(crate) struct Consent {
    id: String,
    command_line: bool,
    causes: Vec<String>,
    owner: Owner,
    permissions: Vec<String>,
    protected: crate::guarded::Labels,
    target: Target,
    args: Value,
}

impl Consent {
    pub(crate) fn new(
        definition: &Definition,
        review: &Review,
        args: &Value,
        command_line: bool,
    ) -> Self {
        let mut target = review.target.clone();
        // These are write preconditions, not a change of destination.
        target.revision = None;
        target.save_generation = None;
        // Retain ranges, but not the direction in which they were selected.
        match &mut target.selection {
            Some(crate::Selection::Caret(_)) => target.selection = None,
            Some(
                crate::Selection::Text { cursor, range }
                | crate::Selection::Lines { cursor, range },
            ) => *cursor = range.start,
            _ => {}
        }
        let mut args = args.clone();
        remove_captions(&definition.parameters, &mut args);

        Self {
            id: definition.id.clone(),
            command_line,
            causes: review.causes.clone(),
            owner: definition.owner.clone(),
            permissions: review.permissions.clone(),
            protected: review.protected.clone(),
            target,
            args,
        }
    }
}

#[derive(Default)]
pub struct Confirmations(VecDeque<Consent>);

impl Confirmations {
    pub(crate) fn contains(&self, key: &Consent) -> bool {
        self.0.contains(key)
    }

    pub(crate) fn remember(&mut self, key: Consent) {
        if self.0.len() == 128 {
            self.0.pop_front();
        }
        self.0.push_back(key);
    }
}

/// Created only by dispatch after checking the caller. Never place this in a binding or a macro.
pub struct Interaction {
    pub(crate) generation: Arc<()>,
    pub(crate) invocation: Invocation,
    pub(crate) review: Review,
    pub(crate) args: Value,
    pub(crate) consent: Option<Consent>,
}

impl Interaction {
    pub fn review(&self) -> &Review {
        &self.review
    }

    pub fn cancellation(&self) -> &crate::Cancellation {
        self.invocation.call.cancellation()
    }

    pub fn pending(&self) -> (Execution, Completion<Value>) {
        self.invocation.pending()
    }

    pub fn public_arguments(&self) -> &Value {
        &self.args
    }

    /// Only the focused input supplies data. Serde errors are reduced to a stable code.
    pub fn parse_answer(
        &self,
        mut text: zeroize::Zeroizing<String>,
    ) -> CommandResult<crate::GuardedValue> {
        use crate::{GuardedValue, Type};
        let field = self
            .review
            .missing
            .first()
            .ok_or_else(|| Failure::failed("unexpected_input"))?;
        let invalid = || Failure::failed("invalid_parameter").field(&field.name);
        let data = match &field.kind {
            Type::Sensitive { inner, permission } if **inner == Type::String => {
                return GuardedValue::credential(text, permission);
            }
            kind if kind.is_sensitive() => {
                return Err(Failure::denied("sensitive_reference_required"));
            }
            Type::String | Type::Choice(_) => Value::String(std::mem::take(&mut *text)),
            _ => serde_json::from_str(&text).map_err(|_| invalid())?,
        };
        if !field.kind.accepts(&data) {
            return Err(invalid());
        }
        Ok(GuardedValue::public(data))
    }

    pub fn answer<H: Host>(
        self,
        value: crate::GuardedValue,
        registry: &Registry<H>,
        host: &mut H,
        ui: Ui<'_, '_, H>,
    ) -> Execution {
        let Some(field) = self.review.missing.first() else {
            return Execution::failure(Failure::failed("unexpected_input"));
        };
        if !registry.is_current(&self.invocation.id, &self.generation) {
            return Execution::failure(Failure::unavailable("changed_command"));
        }
        let mut args = self.invocation.guarded.map_or_else(
            || crate::GuardedValue::public(self.args),
            std::sync::Arc::unwrap_or_clone,
        );
        if let Err(error) = args.insert_at(&field.path, value) {
            return Execution::failure(error);
        }
        registry.dispatch(
            &self.invocation.id,
            args,
            self.invocation.call,
            host,
            ui,
            None,
        )
    }

    pub fn approve<H: Host>(
        self,
        registry: &Registry<H>,
        host: &mut H,
        ui: Ui<'_, '_, H>,
    ) -> Execution {
        let Some(consent) = self.consent else {
            return Execution::failure(Failure::denied("confirmation_required"));
        };
        if !registry.is_current(&self.invocation.id, &self.generation) {
            return Execution::failure(Failure::unavailable("changed_command"));
        }
        let args = self.invocation.guarded.map_or_else(
            || crate::GuardedValue::public(self.args),
            std::sync::Arc::unwrap_or_clone,
        );
        // Confirmation repeats exactly the reviewed operation. Only this path
        // retains the syntax. New form input is always a literal value.
        let call = if consent.command_line {
            self.invocation.call.with_command_line(&self.invocation.id)
        } else {
            self.invocation.call
        };
        registry.dispatch(&self.invocation.id, args, call, host, ui, Some(consent))
    }
}
