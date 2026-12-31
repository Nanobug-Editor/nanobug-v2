use super::fields::Fields;
use super::*;
use crate::{History, OriginKind, Parameter, Type, Visibility};

fn combined_target(a: TargetKind, b: TargetKind) -> TargetKind {
    use TargetKind::*;
    match (a, b) {
        (Document, _) | (_, Document) => Document,
        (File, _) | (_, File) => File,
        (Focused, _) | (_, Focused) => Focused,
        (Pane, _) | (_, Pane) => Pane,
        (Project, _) | (_, Project) => Project,
        _ => Global,
    }
}

impl Catalog {
    /// Validate a complete replacement before publishing any new command.
    pub fn compile<H: Host>(&self, registry: &Registry<H>) -> CommandResult<Vec<Plan>> {
        let mut plans = self.compile_dependencies_first(registry)?;
        plans.sort_unstable_by_key(|(index, _)| *index);
        Ok(plans.into_iter().map(|(_, plan)| plan).collect())
    }

    pub(super) fn compile_dependencies_first<H: Host>(
        &self,
        registry: &Registry<H>,
    ) -> CommandResult<Vec<(usize, Plan)>> {
        let mut indices = BTreeMap::new();
        for (index, command) in self.commands.iter().enumerate() {
            let id = &command.id;
            let path = format!("commands[{index}].id");
            if !id.starts_with("user.") || crate::definition::namespace(id).is_err() {
                return Err(Failure::failed("invalid_id").field(&path));
            }
            if indices.insert(id.as_str(), index).is_some()
                || registry
                    .definition(id)
                    .is_some_and(|d| !matches!(d.owner, Owner::Composite(_)))
            {
                return Err(Failure::failed("duplicate_id").field(&path));
            }
        }
        // Explicit stack: cycles and deep files are diagnosed before Rust handler recursion.
        let mut visiting = vec![false; self.commands.len()];
        let mut done = vec![false; self.commands.len()];
        let mut plans = Vec::<(usize, Plan)>::new();
        let mut published = vec![None::<usize>; self.commands.len()];
        for start in 0..self.commands.len() {
            if done[start] {
                continue;
            }
            let mut pending = vec![(start, 0)];
            while let Some((index, step)) = pending.pop() {
                visiting[index] = true;
                let command = &self.commands[index];
                if let Some(item) = command.steps.get(step) {
                    pending.push((index, step + 1));
                    if let Some(&next) = indices.get(item.command.as_str()) {
                        if visiting[next] {
                            return Err(Failure::failed("composite_cycle")
                                .field(&format!("commands[{index}].steps[{step}].command")));
                        }
                        if !done[next] {
                            pending.push((next, 0));
                        }
                    }
                    continue;
                }
                // Post-order: a dependency that was visited but has no plan
                // also keeps its caller disabled, including optional steps.
                visiting[index] = false;
                done[index] = true;
                if command
                    .steps
                    .iter()
                    .any(|item| match indices.get(item.command.as_str()) {
                        Some(next) => published[*next].is_none(),
                        None => {
                            self.missing.contains(&item.command)
                                && registry
                                    .definition(&item.command)
                                    .is_none_or(|d| matches!(d.owner, Owner::Composite(_)))
                        }
                    })
                {
                    continue;
                }
                let plan = command.compile(index, |id| match indices.get(id) {
                    Some(index) => Some(plans[published[*index]?].1.definition()),
                    None => registry
                        .definition(id)
                        .filter(|d| !matches!(d.owner, Owner::Composite(_))),
                })?;
                published[index] = Some(plans.len());
                plans.push((index, plan));
            }
        }
        Ok(plans)
    }
}

impl Composite {
    fn compile<'a>(
        &self,
        index: usize,
        lookup: impl Fn(&str) -> Option<&'a Definition>,
    ) -> CommandResult<Plan> {
        let path = format!("commands[{index}]");
        if self.steps.is_empty() {
            return Err(Failure::failed("empty_composite").field(&format!("{path}.steps")));
        }
        let mut risk = Risk::Low;
        let mut reversible = true;
        let mut history = History::None;
        let mut inputs = self.inputs.clone();
        let mut target = TargetKind::Global;
        let mut conditions = Vec::new();
        let mut contracts = BTreeMap::new();
        let mut fields =
            Fields::new(&self.inputs).map_err(|e| e.field(&format!("{path}.inputs")))?;
        for (index, step) in self.steps.iter().enumerate() {
            let at = format!("{path}.steps[{index}]");
            let condition = step
                .when
                .as_deref()
                .map(str::parse::<nanobug_conditions::When>)
                .transpose()
                .map_err(|e| {
                    Failure::failed("invalid_condition").field(&format!("{at}.when@{}", e.offset))
                })?;
            if let Some(when) = &condition {
                fields
                    .check_condition(when)
                    .map_err(|e| e.field(&format!("{at}.when")))?;
            }
            conditions.push(condition);
            let callee = lookup(&step.command).ok_or_else(|| {
                Failure::unavailable("unknown_command").field(&format!("{at}.command"))
            })?;
            contracts
                .entry(step.command.clone())
                .or_insert_with(|| callee.clone());
            risk = risk.combine(risk::project(callee, step, &mut inputs));
            // Only host-owned document edits give us an atomic, versioned undo receipt.
            // A skipped or optional operation could still run on the next invocation.
            reversible &= !step.independent
                && (callee.owner == Owner::Host || callee.aggregate)
                && matches!(&callee.history, History::Undoable(stack) if stack == "document")
                && callee.target == TargetKind::Document;
            if self.rollback && !reversible {
                return Err(Failure::failed("unsafe_rollback").field(&format!("{at}.command")));
            }
            match callee.history {
                History::None => {}
                History::Irreversible => history = History::Irreversible,
                _ if history == History::None => history = History::Conditional("document".into()),
                _ => {}
            }
            target = combined_target(target, callee.target);
            let preset = callee.aliases.iter().find(|a| a.id == step.command);
            for (name, operand) in &step.args {
                let field = format!("{at}.args.{name}");
                let parameter = callee
                    .parameters
                    .iter()
                    .find(|p| p.name == *name)
                    .ok_or_else(|| Failure::failed("unknown_parameter").field(&field))?;
                fields
                    .infer(operand, Some(&parameter.kind))
                    .map_err(|e| e.field(&field))?;
                if let Some(constant) = preset.and_then(|preset| preset.preset.get(name))
                    && !matches!(operand, Operand::Value { value } if value == constant)
                {
                    return Err(Failure::failed("preset_conflict").field(&field));
                }
            }
            if let Some(name) = &step.name {
                fields
                    .add(name, &callee.result, step.optional || step.when.is_some())
                    .map_err(|e| e.field(&format!("{at}.name")))?;
            }
        }
        let mut definition = Definition::new(&self.name, target)
            .owner(Owner::Composite(self.id.clone()))
            .visibility(Visibility::Public)
            .sources([
                OriginKind::User,
                OriginKind::Macro,
                OriginKind::Composite,
                OriginKind::Plugin,
                OriginKind::Background,
            ])
            .risk(risk);
        definition.id.clone_from(&self.id);
        definition.aggregate = true;
        definition.history = if reversible {
            History::Undoable("document".into())
        } else {
            history
        };
        definition.parameters = inputs;
        if !self.output.is_empty() {
            let mut output = Vec::new();
            for (name, operand) in &self.output {
                let ty = fields
                    .infer(operand, None)
                    .map_err(|e| e.field(&format!("{path}.output.{name}")))?;
                output.push(Parameter::new(name, ty));
            }
            definition.result = Type::Object(output);
        }
        definition.validate().map_err(|e| e.field(&path))?;
        Ok(Plan {
            definition,
            command: self.clone(),
            conditions,
            contracts,
        })
    }
}
