//! Typed, reusable command sequences. Definitions never supply their own authority.
use crate::{
    Call, CommandResult, Definition, Failure, Host, Invocation, Owner, Registry, Risk, TargetKind,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

mod compile;
mod fields;
mod publish;
mod risk;
mod run;
pub use fields::compatible;
pub(crate) use publish::Published;
pub use run::{Advance, Run};

#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Catalog {
    /// Explicitly retained unresolved references. Dependants stay dormant until
    /// their targets are present and the entire graph type checks again.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub missing: BTreeSet<String>,
    #[serde(default)]
    pub commands: Vec<Composite>,
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Composite {
    pub id: String,
    /// Local profile provenance. Never part of a portable recipe or a run-time grant.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub import_review: Option<String>,
    pub name: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub inputs: Vec<crate::Parameter>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub rollback: bool,
    pub steps: Vec<Step>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub output: BTreeMap<String, Operand>,
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Step {
    pub command: String,
    pub name: Option<String>,
    pub when: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub optional: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub independent: bool,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub args: BTreeMap<String, Operand>,
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged, deny_unknown_fields)]
pub enum Operand {
    Value {
        value: serde_json::Value,
    },
    Reference {
        from: String,
        fallback: Option<Box<Operand>>,
    },
}

pub struct Plan {
    definition: Definition,
    command: Composite,
    conditions: Vec<Option<nanobug_conditions::When>>,
    contracts: BTreeMap<String, Definition>,
}

impl Plan {
    pub fn definition(&self) -> &Definition {
        &self.definition
    }
}
