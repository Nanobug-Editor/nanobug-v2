//! Project only host-classified risk onto user inputs. Runtime checks still apply to each receiver.
use super::{Operand, Step};
use crate::{Definition, Parameter, Risk, Type};
use serde_json::Value;

/// A result-dependent argument cannot be known at import or palette time. Review all of its
/// possible classifications conservatively, including flags inside objects and lists.
fn nested(kind: &Type, value: Option<&Value>) -> Risk {
    match kind {
        Type::Object(fields) => fields.iter().fold(Risk::Low, |risk, field| {
            let actual =
                value.and_then(|object| object.get(&field.name).or(field.default.as_ref()));
            if value.is_some() && actual.is_none() && !field.required {
                risk
            } else {
                risk.combine(classify(field, actual))
            }
        }),
        Type::List(item) => match value.and_then(Value::as_array) {
            Some(items) => items.iter().fold(Risk::Low, |risk, value| {
                risk.combine(nested(item, Some(value)))
            }),
            None => nested(item, None),
        },
        _ => Risk::Low,
    }
}

fn classify(field: &Parameter, actual: Option<&Value>) -> Risk {
    field
        .risks
        .iter()
        .filter(|(trigger, _)| actual.is_none_or(|value| value == trigger))
        .fold(nested(&field.kind, actual), |risk, (_, option)| {
            risk.combine(*option)
        })
}

fn input<'a>(fields: &'a mut [Parameter], path: &str) -> Option<&'a mut Parameter> {
    let mut parts = path.strip_prefix("input.")?.split('.');
    let name = parts.next()?;
    let mut field = fields.iter_mut().find(|p| p.name == name)?;
    for name in parts {
        let Type::Object(children) = &mut field.kind else {
            return None;
        };
        field = children.iter_mut().find(|p| p.name == name)?;
    }
    Some(field)
}

pub(super) fn project(definition: &Definition, step: &Step, inputs: &mut [Parameter]) -> Risk {
    let alias = definition.aliases.iter().find(|a| a.id == step.command);
    let mut risk = definition.risk;
    for parameter in &definition.parameters {
        let actual = match step.args.get(&parameter.name) {
            Some(Operand::Value { value }) => Some(value),
            Some(Operand::Reference {
                from,
                fallback: None,
            }) if from.starts_with("input.") => {
                if let Some(field) = input(inputs, from) {
                    for rule in &parameter.risks {
                        if field.kind.accepts(&rule.0) && !field.risks.contains(rule) {
                            field.risks.push(rule.clone());
                        }
                    }
                    risk = risk.combine(nested(&parameter.kind, None));
                    continue;
                }
                None
            }
            Some(Operand::Reference { .. }) => None,
            None => {
                let value = alias
                    .and_then(|a| a.preset.get(&parameter.name))
                    .or(parameter.default.as_ref());
                if value.is_none() && !parameter.required {
                    continue;
                }
                value
            }
        };
        risk = risk.combine(classify(parameter, actual));
    }
    risk
}
