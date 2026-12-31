//! A shared wire schema for input validation, argument forms and result checking.
use crate::{CommandResult, Failure};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeSet;

/// An empty parameter object serializes as `{}`, unlike the unit result `()`.
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize)]
pub struct NoArgs {}

/// JSON numbers use the same domains as serde_json: i64, u64 and finite f64.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Type {
    Unit,
    Bool,
    String,
    Integer,
    Unsigned,
    Number,
    Choice(Vec<String>),
    List(Box<Type>),
    Object(Vec<Parameter>),
    Sensitive {
        inner: Box<Type>,
        permission: String,
    },
    /// An explicitly unstructured payload, e.g. a plugin-owned opaque argument.
    Json,
}

impl Type {
    pub fn choices(names: impl IntoIterator<Item = impl Into<String>>) -> Self {
        Self::Choice(names.into_iter().map(Into::into).collect())
    }

    pub fn is_sensitive(&self) -> bool {
        match self {
            Self::Sensitive { .. } => true,
            Self::List(inner) => inner.is_sensitive(),
            Self::Object(fields) => fields.iter().any(|field| field.kind.is_sensitive()),
            _ => false,
        }
    }

    pub fn accepts(&self, value: &Value) -> bool {
        self.check(&mut value.clone()).is_ok()
    }

    pub(crate) fn check(&self, value: &mut Value) -> CommandResult<()> {
        self.normalize(value, Mode::Complete)
    }

    fn normalize(&self, value: &mut Value, mode: Mode) -> CommandResult<()> {
        let matches = match self {
            Self::Sensitive { inner, .. } => return inner.check(value),
            Self::Unit => value.is_null(),
            Self::Bool => value.is_boolean(),
            Self::String => value.is_string(),
            Self::Integer => value.is_i64(),
            Self::Unsigned => value.is_u64(),
            Self::Number => value.is_number(),
            Self::Choice(values) => value
                .as_str()
                .is_some_and(|s| values.iter().any(|v| v == s)),
            Self::List(inner) => {
                if let Some(list) = value.as_array_mut() {
                    return list
                        .iter_mut()
                        .try_for_each(|item| inner.normalize(item, mode));
                }
                false
            }
            Self::Object(fields) => return normalize_fields(fields, value, mode),
            Self::Json => true,
        };
        if matches {
            Ok(())
        } else {
            Err(Failure::failed("invalid_parameter"))
        }
    }

    pub(crate) fn validate(&self) -> CommandResult<()> {
        match self {
            Self::Choice(values)
                if values.is_empty()
                    || values.iter().collect::<BTreeSet<_>>().len() != values.len() =>
            {
                Err(Failure::failed("invalid_choices"))
            }
            Self::Sensitive { inner, permission } => {
                if permission.trim().is_empty() {
                    return Err(Failure::failed("invalid_sensitive_permission"));
                }
                inner.validate()
            }
            Self::List(inner) => inner.validate(),
            Self::Object(fields) => validate_fields(fields),
            _ => Ok(()),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Parameter {
    pub name: String,
    pub kind: Type,
    pub default: Option<Value>,
    pub required: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub risks: Vec<(Value, crate::Risk)>,
    #[serde(skip)]
    pub(crate) display_only: bool,
}

impl Parameter {
    pub fn new(name: impl Into<String>, kind: Type) -> Self {
        Self {
            name: name.into(),
            kind,
            default: None,
            required: true,
            risks: Vec::new(),
            display_only: false,
        }
    }

    /// A matching option can raise, but never lower, the operation's declared risk.
    pub fn risk_when(mut self, value: impl Into<Value>, risk: crate::Risk) -> Self {
        self.risks.push((value.into(), risk));
        self
    }

    /// For a host-owned string caption only. Imported manifests cannot exclude an argument.
    pub fn display_only(mut self) -> Self {
        self.display_only = true;
        self
    }

    pub fn sensitive(mut self, permission: impl Into<String>) -> Self {
        self.kind = Type::Sensitive {
            inner: Box::new(self.kind),
            permission: permission.into(),
        };
        self
    }

    pub fn optional(mut self) -> Self {
        self.required = false;
        self
    }

    pub fn default_value(mut self, value: impl Into<Value>) -> Self {
        self.default = Some(value.into());
        self.optional()
    }
}

pub(crate) fn validate_fields(parameters: &[Parameter]) -> CommandResult<()> {
    let mut names = BTreeSet::new();
    for field in parameters {
        if field.name.is_empty() {
            return Err(Failure::failed("invalid_parameter_name"));
        }
        if !names.insert(&field.name) {
            return Err(Failure::failed("duplicate_parameter").field(&field.name));
        }
        field.kind.validate()?;
        if field.display_only && (field.kind != Type::String || !field.risks.is_empty()) {
            return Err(Failure::failed("invalid_display_parameter").field(&field.name));
        }
        if field.kind.is_sensitive() && (field.default.is_some() || !field.risks.is_empty()) {
            return Err(Failure::failed("sensitive_literal").field(&field.name));
        }
        if field
            .risks
            .iter()
            .any(|(value, _)| !field.kind.accepts(value))
        {
            return Err(Failure::failed("invalid_risk_option").field(&field.name));
        }
        if field
            .default
            .as_ref()
            .is_some_and(|v| !field.kind.accepts(v))
        {
            return Err(Failure::failed("invalid_default").field(&field.name));
        }
    }
    Ok(())
}

#[derive(Clone, Copy, Eq, PartialEq)]
pub(crate) enum Mode {
    /// Require the entire shape, e.g. a result or a default.
    Complete,
    /// A partial argument object with fully formed preset values.
    Preset,
    /// Validate provided values, fill defaults, and retain omissions for a prompt.
    Input,
}

pub(crate) fn normalize_fields(
    fields: &[Parameter],
    args: &mut Value,
    mode: Mode,
) -> CommandResult<()> {
    let map = args
        .as_object_mut()
        .ok_or_else(|| Failure::failed("invalid_arguments"))?;
    if map
        .keys()
        .any(|name| !fields.iter().any(|p| &p.name == name))
    {
        return Err(Failure::failed("unknown_parameter"));
    }
    for field in fields {
        if mode != Mode::Preset
            && let Some(default) = &field.default
        {
            map.entry(&field.name).or_insert_with(|| default.clone());
        } else if mode == Mode::Input && field.required && matches!(field.kind, Type::Object(_)) {
            map.entry(&field.name)
                .or_insert_with(|| Value::Object(Default::default()));
        }
        if let Some(value) = map.get_mut(&field.name) {
            let nested = if mode == Mode::Preset {
                Mode::Complete
            } else {
                mode
            };
            field
                .kind
                .normalize(value, nested)
                .map_err(|e| e.field(&field.name))?;
        } else if mode == Mode::Complete && field.required {
            return Err(Failure::failed("missing_parameter").field(&field.name));
        }
    }
    Ok(())
}
