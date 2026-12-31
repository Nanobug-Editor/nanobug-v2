//! An exchange file carries contracts and references, never an answer to a
//! guarded prompt. Scrub before a draft reaches the palette or the serializer.
use super::*;
use nanobug::commands::{Parameter, Type, composites::Operand};

fn scrub_fields(fields: &mut [Parameter]) {
    for field in fields {
        if field.kind.is_sensitive() {
            field.default = None;
            field.risks.clear();
        }
        let mut nested = &mut field.kind;
        loop {
            match nested {
                Type::List(inner) | Type::Sensitive { inner, .. } => nested = inner,
                Type::Object(fields) => {
                    scrub_fields(fields);
                    break;
                }
                _ => break,
            }
        }
    }
}

/// Keep references, but never keep a literal for a protected receiver or
/// anywhere in the fallback chain of a protected source.
fn scrub_operand(value: &mut Operand, private: bool, protected: &impl Fn(&str) -> bool) -> bool {
    match value {
        Operand::Value { .. } => !private,
        Operand::Reference { from, fallback } => {
            let private = private || protected(from);
            if fallback
                .as_deref_mut()
                .is_some_and(|value| !scrub_operand(value, private, protected))
            {
                *fallback = None;
            }
            true
        }
    }
}

type Output = (String, String);
type Steps = BTreeMap<String, String>;

fn named_steps(command: &Composite) -> Steps {
    command
        .steps
        .iter()
        .filter_map(|step| Some((step.name.clone()?, step.command.clone())))
        .collect()
}

enum Source {
    Public,
    Private,
    Output(Output),
}

/// A receiver can rename a protected output any number of times. Walk
/// reverse references to a fixed point, including consumers of a whole object.
/// A malformed cycle cannot cause recursion or visit the same field twice.
fn private_results(
    bundle: &Bundle,
    source: &impl Fn(&str, &Steps, &str) -> Source,
) -> BTreeSet<Output> {
    let mut consumers = BTreeMap::<Output, Vec<Output>>::new();
    let mut pending = Vec::new();
    for command in std::iter::once(&bundle.global)
        .chain(&bundle.project)
        .flat_map(|s| &s.commands)
    {
        let steps = named_steps(command);
        for (name, operand) in &command.output {
            let Operand::Reference { from, .. } = operand else {
                continue;
            };
            let output = (command.id.clone(), name.clone());
            match source(&command.id, &steps, from) {
                Source::Public => {}
                Source::Private => pending.push(output),
                Source::Output(key) => consumers.entry(key).or_default().push(output),
            }
        }
    }
    let mut private = BTreeSet::new();
    while let Some(key) = pending.pop() {
        if private.insert(key.clone()) {
            if !key.1.is_empty() {
                pending.push((key.0.clone(), String::new()));
            }
            pending.extend(consumers.remove(&key).unwrap_or_default());
        }
    }
    private
}

impl Bundle {
    pub(super) fn scrub(&mut self, registry: &HostRegistry) {
        let mut schemas: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        for section in std::iter::once(&mut self.global).chain(&mut self.project) {
            for command in &mut section.commands {
                scrub_fields(&mut command.inputs);
                schemas.entry(command.id.clone()).or_default().extend(
                    command
                        .inputs
                        .iter()
                        .filter(|p| p.kind.is_sensitive())
                        .map(|p| p.name.clone()),
                );
            }
        }
        let private = |id: &str, name: &str| {
            // Even an installed package's opaque payload may refer to a local
            // credential. Only carry its ID and nonliteral dataflow.
            if nanobug::plugins::package::command_namespace(id).is_some() {
                return true;
            }
            let known = registry.definition(id);
            let supplied = schemas.get(id);
            (known.is_none() && supplied.is_none())
                || supplied.is_some_and(|private| private.contains(name))
                || known.is_some_and(|def| {
                    def.parameters
                        .iter()
                        .any(|p| p.name == name && p.kind.is_sensitive())
                })
        };
        let source = |command: &str, steps: &Steps, from: &str| {
            let mut path = from.split('.');
            let root = path.next();
            let key = path.next().unwrap_or_default();
            if root == Some("input") {
                return if private(command, key) {
                    Source::Private
                } else {
                    Source::Public
                };
            }
            let Some(id) = steps.get(key).filter(|_| root == Some("steps")) else {
                return Source::Private;
            };
            let field = path.next().unwrap_or_default();
            let known = registry.definition(id);
            if nanobug::plugins::package::command_namespace(id).is_some()
                || (known.is_none() && !schemas.contains_key(id))
                || known.is_some_and(|def| match &def.result {
                    Type::Object(fields) if !field.is_empty() => fields
                        .iter()
                        .any(|p| p.name == field && p.kind.is_sensitive()),
                    ty => ty.is_sensitive(),
                })
            {
                return Source::Private;
            }
            Source::Output((id.clone(), field.to_owned()))
        };
        let guarded = private_results(self, &source);
        for section in std::iter::once(&mut self.global).chain(&mut self.project) {
            for binding in &mut section.bindings {
                if let Some(id) = &binding.command {
                    binding.args.retain(|name, _| !private(id, name));
                }
            }
            for command in &mut section.commands {
                let steps = named_steps(command);
                let protected = |from: &str| match source(&command.id, &steps, from) {
                    Source::Public => false,
                    Source::Private => true,
                    Source::Output(key) => guarded.contains(&key),
                };
                for value in command.output.values_mut() {
                    scrub_operand(value, false, &protected);
                }
                for step in &mut command.steps {
                    step.args.retain(|name, value| {
                        scrub_operand(value, private(&step.command, name), &protected)
                    });
                }
            }
        }
    }
}
