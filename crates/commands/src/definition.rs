use crate::{CommandResult, Failure, Parameter, TargetKind, Type, schema};
use crate::{History, OriginKind, Owner, Repeat, Risk, Visibility};
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Alias {
    pub id: String,
    pub preset: Value,
}

impl Alias {
    pub fn new(id: impl Into<String>, preset: Value) -> Self {
        Self {
            id: id.into(),
            preset,
        }
    }
}

pub(crate) fn namespace(id: &str) -> CommandResult<&str> {
    let segment = |s: &str| {
        !s.is_empty()
            && s.bytes()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-'))
    };
    if id.split('.').all(segment)
        && let Some((namespace, _)) = id.rsplit_once('.')
    {
        return Ok(namespace);
    }
    Err(Failure::failed("invalid_id"))
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Definition {
    pub id: String,
    pub name: String,
    /// A verified host plan reports its highest risk here. Only its leaf operations
    /// own the concrete destination and the corresponding consent prompt.
    #[serde(skip)]
    pub(crate) aggregate: bool,
    /// Host-only high-risk operations can require a fresh response for every invocation.
    #[serde(skip)]
    pub(crate) confirm_each_time: bool,
    #[serde(skip)]
    pub(crate) navigates: bool,
    /// Display-only names declared by the registering host. No argument values are exported.
    #[serde(skip)]
    preset_names: Vec<(Value, &'static str)>,
    pub target: TargetKind,
    pub parameters: Vec<Parameter>,
    pub result: Type,
    pub aliases: Vec<Alias>,
    pub owner: Owner,
    pub visibility: Visibility,
    pub permissions: Vec<String>,
    pub sources: Vec<OriginKind>,
    pub repeat: Repeat,
    pub history: History,
    /// An imported definition must be classified by its host before use.
    #[serde(skip_deserializing)]
    pub risk: Risk,
}

impl Definition {
    /// Check a name without requiring the command to be installed in the current project.
    pub fn valid_id(id: &str) -> bool {
        namespace(id).is_ok()
    }

    pub fn new(name: impl Into<String>, target: TargetKind) -> Self {
        Self {
            id: String::new(),
            name: name.into(),
            aggregate: false,
            confirm_each_time: false,
            navigates: false,
            preset_names: Vec::new(),
            target,
            parameters: vec![],
            result: Type::Unit,
            aliases: vec![],
            owner: Owner::Host,
            visibility: Visibility::User,
            permissions: vec![],
            sources: vec![OriginKind::User, OriginKind::Macro, OriginKind::Composite],
            repeat: Repeat::Never,
            history: History::None,
            risk: Risk::Unknown,
        }
    }

    /// Distinguish named presets without rendering arbitrary parameters or credentials.
    pub fn preset_name(mut self, args: Value, name: &'static str) -> Self {
        self.preset_names.push((args, name));
        self
    }

    pub fn name_for(&self, id: &str, args: &Value) -> &str {
        self.preset_names
            .iter()
            .find(|(preset, _)| self.same_preset(id, args, &self.id, preset))
            .map_or(&self.name, |(_, name)| *name)
    }

    pub fn owner(mut self, owner: Owner) -> Self {
        self.owner = owner;
        self
    }

    pub fn visibility(mut self, visibility: Visibility) -> Self {
        self.visibility = visibility;
        self
    }

    pub fn sources(mut self, sources: impl IntoIterator<Item = OriginKind>) -> Self {
        self.sources = sources.into_iter().collect();
        self
    }

    pub fn repeat(mut self, repeat: Repeat) -> Self {
        self.repeat = repeat;
        self
    }

    /// A successful, synchronous host navigation may select the next document of an
    /// untargeted user sequence. Closing a file or merely changing focus does not.
    pub fn navigates(mut self) -> Self {
        self.navigates = true;
        self
    }

    pub fn history(mut self, history: History) -> Self {
        self.history = history;
        self
    }

    pub fn risk(mut self, risk: Risk) -> Self {
        self.risk = risk;
        self
    }

    /// Keep the regular consent and revalidation path, with no approval cache.
    pub fn confirm_each_time(mut self) -> Self {
        self.confirm_each_time = true;
        self
    }

    pub fn permission(mut self, permission: impl Into<String>) -> Self {
        self.permissions.push(permission.into());
        self
    }

    pub fn parameter(mut self, parameter: Parameter) -> Self {
        self.parameters.push(parameter);
        self
    }

    pub fn returns(mut self, result: Type) -> Self {
        self.result = result;
        self
    }

    pub fn alias(mut self, alias: Alias) -> Self {
        self.aliases.push(alias);
        self
    }

    pub(crate) fn validate(&self) -> CommandResult<()> {
        if self.confirm_each_time && (self.owner != Owner::Host || self.risk != Risk::High) {
            return Err(Failure::denied("invalid_confirmation_policy"));
        }
        if self.name.trim().is_empty() {
            return Err(Failure::failed("missing_name"));
        }
        schema::validate_fields(&self.parameters)?;
        self.result.validate()
    }

    /// Compare two bindings of this command without exposing normalized argument values.
    /// An alias or an explicit default can name the same operation as the bare command.
    pub fn same_preset(&self, id: &str, args: &Value, other: &str, preset: &Value) -> bool {
        let known = |id: &str| id == self.id || self.aliases.iter().any(|alias| alias.id == id);
        known(id)
            && known(other)
            && self.normalize(id, args.clone()).is_ok_and(|left| {
                self.normalize(other, preset.clone())
                    .is_ok_and(|right| left == right)
            })
    }

    pub(crate) fn normalize(&self, id: &str, mut args: Value) -> CommandResult<Value> {
        let map = args
            .as_object_mut()
            .ok_or_else(|| Failure::failed("invalid_arguments"))?;
        if let Some(alias) = self.aliases.iter().find(|a| a.id == id) {
            for (name, value) in alias.preset.as_object().expect("validated alias") {
                if map.get(name).is_some_and(|existing| existing != value) {
                    return Err(Failure::failed("preset_conflict").field(name));
                }
                map.insert(name.clone(), value.clone());
            }
        }
        schema::normalize_fields(&self.parameters, &mut args, schema::Mode::Input)?;
        Ok(args)
    }
}
