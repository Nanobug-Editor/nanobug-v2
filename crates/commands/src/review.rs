//! Static review never runs a handler. The host supplies authority, scope and actual inputs.
use crate::{Definition, Owner, Parameter, Risk, Target, Type};
use serde_json::Value;

impl Risk {
    /// Combine steps conservatively. An unclassified step always needs investigation.
    pub fn combine(self, other: Self) -> Self {
        use Risk::*;
        match (self, other) {
            (Unknown, _) | (_, Unknown) => Unknown,
            (High, _) | (_, High) => High,
            (Medium, _) | (_, Medium) => Medium,
            _ => Low,
        }
    }
}

/// The caption is for display. The segment list, including literal dots in keys, drives insertion.
#[derive(Clone, Debug)]
pub struct Missing {
    pub name: String,
    pub path: Vec<String>,
    pub kind: Type,
}

/// Feedback for an import preview, palette, binding, or an interactive caller.
#[derive(Clone, Debug)]
pub struct Review {
    pub id: String,
    pub target: Target,
    pub owner: Owner,
    pub risk: Risk,
    pub causes: Vec<String>,
    pub missing: Vec<Missing>,
    pub permissions: Vec<String>,
    pub(crate) protected: crate::guarded::Labels,
}

impl Review {
    pub(crate) fn new(definition: &Definition, args: &Value, request: &crate::Invocation) -> Self {
        // Retain the destination permissions for review, never the credential or its value.
        let protected = request
            .guarded
            .as_ref()
            .map(|args| args.labels.clone())
            .unwrap_or_default();
        Self::classify(definition, args, request.target.clone(), protected)
    }

    pub(crate) fn classify(
        definition: &Definition,
        args: &Value,
        target: Target,
        protected: crate::guarded::Labels,
    ) -> Self {
        let mut permissions = definition.permissions.clone();
        permissions.extend(protected.values().flatten().cloned());
        permissions.sort();
        permissions.dedup();
        let mut review = Self {
            id: definition.id.clone(),
            target,
            protected,
            permissions,
            owner: definition.owner.clone(),
            risk: definition.risk,
            causes: Vec::new(),
            missing: Vec::new(),
        };
        review.fields(&definition.parameters, args, &mut Vec::new());
        review
    }

    pub(crate) fn check(
        &self,
        call: &crate::Call,
        host: &impl crate::Host,
    ) -> crate::CommandResult<()> {
        use crate::Failure;
        if self.risk == Risk::Unknown {
            return Err(Failure::denied("risk_unverified"));
        }
        if let Some(field) = self.missing.first()
            && !call.interactive()
        {
            return Err(Failure::failed("missing_parameter").field(&field.name));
        }
        if self.risk == Risk::High && !call.interactive() {
            return Err(Failure::denied("confirmation_required"));
        }
        for field in &self.missing {
            match &field.kind {
                Type::Sensitive { inner, permission } if **inner == Type::String => {
                    if !call.permits(permission)
                        || !host.sensitive_access(&self.owner, permission, &self.target)
                    {
                        return Err(Failure::denied("sensitive_access"));
                    }
                }
                kind if kind.is_sensitive() => {
                    return Err(Failure::denied("sensitive_reference_required"));
                }
                _ => {}
            }
        }
        Ok(())
    }

    fn fields(&mut self, fields: &[Parameter], args: &Value, path: &mut Vec<String>) {
        for field in fields {
            path.push(field.name.clone());
            if let Some(value) = args.get(&field.name) {
                for (trigger, risk) in &field.risks {
                    if trigger == value {
                        self.risk = self.risk.combine(*risk);
                        self.causes.push(path.join("."));
                    }
                }
                self.nested(&field.kind, value, path);
            } else if field.required {
                self.missing.push(Missing {
                    name: path.join("."),
                    path: path.clone(),
                    kind: field.kind.clone(),
                });
            }
            path.pop();
        }
    }

    fn nested(&mut self, kind: &Type, value: &Value, path: &mut Vec<String>) {
        match kind {
            Type::Object(fields) => self.fields(fields, value, path),
            Type::List(inner) => {
                for (index, item) in value.as_array().into_iter().flatten().enumerate() {
                    path.push(index.to_string());
                    self.nested(inner, item, path);
                    path.pop();
                }
            }
            _ => {}
        }
    }
}
