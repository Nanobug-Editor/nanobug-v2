//! Resolve schema paths independently of values. A projected field can never shed a parent label.
use super::Operand;
use crate::{CommandResult, Failure, Parameter, Type};
use serde_json::Value;
use std::collections::BTreeMap;

pub(super) struct Fields<'a> {
    inputs: &'a [Parameter],
    results: BTreeMap<String, (&'a Type, bool)>,
}

fn invalid() -> Failure {
    Failure::failed("invalid_reference")
}

fn field<'a>(fields: &'a [Parameter], name: &str) -> CommandResult<(&'a Type, bool)> {
    fields
        .iter()
        .find(|p| p.name == name)
        .map(|p| (&p.kind, !p.required && p.default.is_none()))
        .ok_or_else(invalid)
}

fn project(ty: &Type, name: &str, missing: &mut bool) -> CommandResult<Type> {
    match ty {
        Type::Sensitive { inner, permission } => Ok(Type::Sensitive {
            inner: Box::new(project(inner, name, missing)?),
            permission: permission.clone(),
        }),
        Type::Object(parameters) => {
            let (ty, optional) = field(parameters, name)?;
            *missing |= optional;
            Ok(ty.clone())
        }
        Type::List(inner) if name.parse::<usize>().is_ok() => {
            *missing = true;
            Ok((**inner).clone())
        }
        _ => Err(invalid()),
    }
}

/// Whether a projected field can be used as an operand of this type.
pub fn compatible(actual: &Type, expected: &Type) -> bool {
    actual == expected
        || match (actual, expected) {
            (ty, Type::Json) => !ty.is_sensitive(),
            (Type::Unsigned | Type::Integer, Type::Number) | (Type::Choice(_), Type::String) => {
                true
            }
            (Type::Choice(actual), Type::Choice(expected)) => {
                actual.iter().all(|v| expected.contains(v))
            }
            (Type::List(actual), Type::List(expected)) => compatible(actual, expected),
            _ => false,
        }
}

impl<'a> Fields<'a> {
    pub(super) fn new(inputs: &'a [Parameter]) -> CommandResult<Self> {
        crate::schema::validate_fields(inputs)?;
        Ok(Self {
            inputs,
            results: BTreeMap::new(),
        })
    }

    pub(super) fn add(&mut self, name: &str, ty: &'a Type, missing: bool) -> CommandResult<()> {
        if !nanobug_conditions::valid_segment(name) {
            return Err(Failure::failed("invalid_step_name"));
        }
        if self.results.insert(name.into(), (ty, missing)).is_some() {
            return Err(Failure::failed("duplicate_step"));
        }
        Ok(())
    }

    fn lookup(&self, from: &str) -> CommandResult<(Type, bool)> {
        let mut parts = from.split('.');
        let root = parts.next().ok_or_else(invalid)?;
        let key = parts.next().ok_or_else(invalid)?;
        let (ty, mut missing) = match root {
            "input" => field(self.inputs, key)?,
            "steps" => self.results.get(key).copied().ok_or_else(invalid)?,
            _ => return Err(invalid()),
        };
        let ty = parts.try_fold(ty.clone(), |ty, name| project(&ty, name, &mut missing))?;
        Ok((ty, missing))
    }

    pub(super) fn check_condition(&self, when: &nanobug_conditions::When) -> CommandResult<()> {
        use nanobug_conditions::{Kind, context_kind};
        when.validate(|path, expected| {
            let actual = if path.starts_with("steps.") || path.starts_with("input.") {
                let (ty, missing) = self.lookup(path)?;
                if missing {
                    return Err(Failure::failed("fallback_required"));
                }
                match ty {
                    Type::Bool => Kind::Bool,
                    Type::String | Type::Choice(_) => Kind::Text,
                    ty if ty.is_sensitive() => return Err(Failure::denied("sensitive_condition")),
                    _ => return Err(Failure::failed("condition_type")),
                }
            } else {
                context_kind(path).ok_or_else(invalid)?
            };
            if actual != expected {
                return Err(Failure::failed("condition_type"));
            }
            Ok(())
        })
    }

    pub(super) fn infer(&self, value: &Operand, expected: Option<&Type>) -> CommandResult<Type> {
        match value {
            Operand::Value { value } => {
                if let Some(ty) = expected {
                    if ty.is_sensitive() {
                        return Err(Failure::denied("sensitive_literal"));
                    }
                    if !ty.accepts(value) {
                        return Err(Failure::failed("invalid_parameter"));
                    }
                    return Ok(ty.clone());
                }
                Ok(match value {
                    Value::Null => Type::Unit,
                    Value::Bool(_) => Type::Bool,
                    Value::String(_) => Type::String,
                    Value::Number(n) if n.is_u64() => Type::Unsigned,
                    Value::Number(n) if n.is_i64() => Type::Integer,
                    Value::Number(_) => Type::Number,
                    _ => Type::Json,
                })
            }
            Operand::Reference { from, fallback } => {
                let (ty, missing) = self.lookup(from)?;
                if let Some(fallback) = fallback {
                    self.infer(fallback, Some(&ty))?;
                } else if missing {
                    return Err(Failure::failed("fallback_required"));
                }
                if expected.is_some_and(|expected| !compatible(&ty, expected)) {
                    return Err(Failure::failed("incompatible_type"));
                }
                Ok(ty)
            }
        }
    }
}
