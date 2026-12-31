//! In-memory command data. Labels are structural paths, not user-supplied JSON attributes.
//! There is intentionally no Serialize, Deserialize, Deref, or unguarded getter.
use crate::{Call, CommandResult, Failure, Host, Origin, Owner, Type};
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt,
};
use zeroize::Zeroize;

pub(crate) type Labels = BTreeMap<Vec<String>, BTreeSet<String>>;

#[derive(Clone)]
pub struct GuardedValue {
    pub(crate) data: Value,
    pub(crate) labels: Labels,
}

impl fmt::Debug for GuardedValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("GuardedValue(..)")
    }
}

fn wipe(data: &mut Value) {
    match data {
        Value::String(text) => text.zeroize(),
        Value::Object(fields) => fields.values_mut().for_each(wipe),
        Value::Array(items) => items.iter_mut().for_each(wipe),
        _ => {}
    }
}

fn node_mut<'a>(root: &'a mut Value, path: &[String]) -> Option<&'a mut Value> {
    path.iter().try_fold(root, |value, part| match value {
        Value::Array(list) => list.get_mut(part.parse::<usize>().ok()?),
        Value::Object(map) => map.get_mut(part),
        _ => None,
    })
}

impl Drop for GuardedValue {
    fn drop(&mut self) {
        if self.is_sensitive() {
            wipe(&mut self.data);
        }
    }
}

impl GuardedValue {
    /// Use for ordinary constants, never for a secret stored in a binding.
    pub fn public(data: Value) -> Self {
        Self {
            data,
            labels: Labels::new(),
        }
    }

    /// A session-only capability held by trusted code. Never accept a credential from JSON.
    pub fn credential(
        secret: zeroize::Zeroizing<String>,
        permission: impl Into<String>,
    ) -> CommandResult<Self> {
        if secret.len() > 2048 {
            return Err(Failure::failed("invalid_credential"));
        }
        Self::protected_text(secret, permission)
    }

    /// Carry an existing native text operand through confirmation without exposing it
    /// to observers or recordings. Credential entry keeps its separate size limit.
    pub fn protected_text(
        mut secret: zeroize::Zeroizing<String>,
        permission: impl Into<String>,
    ) -> CommandResult<Self> {
        let permission = permission.into();
        if secret.is_empty() || permission.trim().is_empty() {
            return Err(Failure::failed("invalid_credential"));
        }
        Ok(Self {
            data: Value::String(std::mem::take(&mut *secret)),
            labels: Labels::from([(Vec::new(), BTreeSet::from([permission]))]),
        })
    }

    pub fn is_sensitive(&self) -> bool {
        !self.labels.is_empty()
    }

    /// Rebuild an argument or explicit output from individual results, preserving every label.
    pub fn object(fields: impl IntoIterator<Item = (impl Into<String>, Self)>) -> Self {
        let mut output = Self::public(Value::Object(Default::default()));
        for (name, value) in fields {
            output.insert(name.into(), value);
        }
        output
    }

    fn insert(&mut self, name: String, mut value: Self) {
        self.data[&name] = value.data.take();
        self.attach(&[name], std::mem::take(&mut value.labels));
    }

    pub(crate) fn insert_at(&mut self, path: &[String], mut value: Self) -> CommandResult<()> {
        let invalid = || Failure::failed("unexpected_input");
        let (name, parent) = path.split_last().ok_or_else(invalid)?;
        let Some(Value::Object(fields)) = node_mut(&mut self.data, parent) else {
            return Err(invalid());
        };
        if fields.contains_key(name) {
            return Err(invalid());
        }
        fields.insert(name.clone(), value.data.take());
        self.attach(path, std::mem::take(&mut value.labels));
        Ok(())
    }

    fn attach(&mut self, prefix: &[String], labels: Labels) {
        for (path, permissions) in labels {
            let mut joined = prefix.to_vec();
            joined.extend(path);
            self.labels.entry(joined).or_default().extend(permissions);
        }
    }

    pub fn field(&self, name: &str) -> Option<Self> {
        Some(self.project(name, self.data.get(name)?))
    }

    pub fn item(&self, index: usize) -> Option<Self> {
        Some(self.project(&index.to_string(), self.data.get(index)?))
    }

    fn project(&self, name: &str, value: &Value) -> Self {
        let mut output = Self::public(value.clone());
        for (path, grants) in &self.labels {
            if path.first().is_none_or(|part| part == name) {
                let rest = path.iter().skip(1).cloned().collect();
                output
                    .labels
                    .entry(rest)
                    .or_default()
                    .extend(grants.iter().cloned());
            }
        }
        output
    }

    /// Produce a display-only copy. Mask an entire subtree when its parent is protected.
    pub fn redacted(&self) -> Value {
        let mut data = self.data.clone();
        for path in self.labels.keys() {
            let Some(value) = node_mut(&mut data, path) else {
                continue;
            };
            wipe(value);
            *value = Value::Null;
        }
        data
    }

    /// Explicit delivery to a host-issued recipient, after checking current authority.
    pub fn expose(&self, recipient: &Call, host: &impl Host) -> CommandResult<&Value> {
        if recipient.cancellation().is_cancelled() {
            return Err(Failure::cancelled());
        }
        if self.is_sensitive() {
            recipient.check_registrations(host, host.active_registry())?;
        }
        for permission in self.labels.values().flatten() {
            if !recipient.permits(permission) || recipient.chain().any(|origin| {
                matches!(origin, Origin::Plugin(id) if !host.sensitive_access(&Owner::Plugin(id.clone()), permission, recipient.target()))
            }) {
                return Err(Failure::denied("sensitive_access"));
            }
        }
        Ok(&self.data)
    }

    pub(crate) fn verify_inputs(
        &self,
        definition: &crate::Definition,
        call: &Call,
        host: &impl Host,
    ) -> CommandResult<()> {
        let mut expected = Labels::new();
        mark_fields(
            &definition.parameters,
            &self.data,
            &mut Vec::new(),
            &mut expected,
        );
        if expected != self.labels {
            return Err(Failure::denied("sensitive_reference_required"));
        }
        self.verify_receiver(&definition.owner, call, host)
    }

    pub(crate) fn verify_receiver(
        &self,
        owner: &Owner,
        call: &Call,
        host: &impl Host,
    ) -> CommandResult<()> {
        self.expose(call, host)?;
        if self
            .labels
            .values()
            .flatten()
            .any(|permission| !host.sensitive_access(owner, permission, call.target()))
        {
            return Err(Failure::denied("sensitive_access"));
        }
        Ok(())
    }

    pub(crate) fn into_public(mut self) -> CommandResult<Value> {
        if self.is_sensitive() {
            return Err(Failure::denied("sensitive_result"));
        }
        Ok(self.data.take())
    }

    pub(crate) fn check(mut self, kind: &Type) -> CommandResult<Self> {
        kind.check(&mut self.data)
            .map_err(|_| Failure::failed("invalid_result"))?;
        mark(kind, &self.data, &mut Vec::new(), &mut self.labels);
        Ok(self)
    }
}

fn mark_fields(
    fields: &[crate::Parameter],
    value: &Value,
    path: &mut Vec<String>,
    labels: &mut Labels,
) {
    for field in fields {
        if let Some(item) = value.get(&field.name) {
            path.push(field.name.clone());
            mark(&field.kind, item, path, labels);
            path.pop();
        }
    }
}

fn mark(kind: &Type, value: &Value, path: &mut Vec<String>, labels: &mut Labels) {
    match kind {
        Type::Sensitive { inner, permission } => {
            labels
                .entry(path.clone())
                .or_default()
                .insert(permission.clone());
            mark(inner, value, path, labels);
        }
        Type::Object(fields) => mark_fields(fields, value, path, labels),
        Type::List(inner) => {
            for (index, item) in value.as_array().into_iter().flatten().enumerate() {
                path.push(index.to_string());
                mark(inner, item, path, labels);
                path.pop();
            }
        }
        _ => {}
    }
}
