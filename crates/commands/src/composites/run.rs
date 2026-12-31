//! One step at a time, with no borrowed host, window, plugin instance or grant across a wait.
use super::*;
use crate::{GuardedValue, Status};
use nanobug_conditions::{Fact, Lookup};
use serde_json::Value;
use std::sync::Arc;

pub enum Advance {
    Invoke {
        id: String,
        args: GuardedValue,
        call: Box<Call>,
    },
    Done(GuardedValue),
}

pub struct Run {
    plan: Arc<Plan>,
    inputs: GuardedValue,
    results: BTreeMap<String, GuardedValue>,
    call: Call,
    owns_rollback: bool,
    registrations: BTreeMap<String, crate::Registration>,
    index: usize,
}

impl Plan {
    pub fn start<H: Host>(
        self: &Arc<Self>,
        invocation: &Invocation,
        args: Value,
        registry: &Registry<H>,
    ) -> Run {
        let mut call = invocation.call.composite(&self.command.id);
        let owns_rollback = self.command.rollback && !call.rollback_active;
        if owns_rollback {
            // The child may only reverse its own writes, never an earlier enclosing
            // macro edit. Nested rollback under an existing owner is handled once.
            call = call.independent_step();
            call.rollback_active = true;
        }
        Run {
            plan: self.clone(),
            // Equivalent re-registrations may serve a new invocation, never take over
            // one that was already waiting. Hold only opaque tokens across a wait.
            registrations: self
                .contracts
                .iter()
                .filter_map(|(id, expected)| {
                    (registry.definition(id)? == expected)
                        .then_some((id.clone(), registry.registration(id)?))
                })
                .collect(),
            inputs: invocation
                .guarded_inputs()
                .cloned()
                .unwrap_or_else(|| GuardedValue::public(args)),
            results: BTreeMap::new(),
            call,
            owns_rollback,
            index: 0,
        }
    }
}

impl Run {
    pub fn rollback_group(&self) -> Option<(u64, crate::HistoryId)> {
        if !self.owns_rollback {
            return None;
        }
        Some((self.call.target.project?, self.call.history_id()?))
    }

    pub fn progress(&self) -> crate::Progress {
        crate::Progress {
            completed: self.index as u64,
            total: Some(self.plan.command.steps.len() as u64),
        }
    }

    /// Adopt only changes acknowledged by the operation, never the currently focused
    /// document or selection as a new baseline.
    fn refresh_target(&mut self, host: &impl Host) -> CommandResult<()> {
        let target =
            (self.index < self.plan.command.steps.len()).then_some(self.plan.definition.target);
        self.call.advance_document(host, target)
    }

    fn lookup(&self, from: &str) -> Option<GuardedValue> {
        let mut parts = from.split('.');
        let value = match parts.next()? {
            "input" => self.inputs.field(parts.next()?)?,
            "steps" => self.results.get(parts.next()?)?.clone(),
            _ => return None,
        };
        parts.try_fold(value, |v, key| {
            v.field(key).or_else(|| v.item(key.parse().ok()?))
        })
    }

    fn operand(&self, operand: &Operand) -> CommandResult<GuardedValue> {
        match operand {
            Operand::Value { value } => Ok(GuardedValue::public(value.clone())),
            Operand::Reference { from, fallback } => {
                if let Some(value) = self.lookup(from) {
                    Ok(value)
                } else if let Some(fallback) = fallback {
                    self.operand(fallback)
                } else {
                    Err(Failure::failed("missing_result"))
                }
            }
        }
    }

    fn assemble(&self, fields: &BTreeMap<String, Operand>) -> CommandResult<GuardedValue> {
        let fields = fields
            .iter()
            .map(|(name, operand)| self.operand(operand).map(|value| (name, value)))
            .collect::<CommandResult<Vec<_>>>()?;
        Ok(GuardedValue::object(fields))
    }

    fn condition(
        &self,
        when: &nanobug_conditions::When,
        context: &impl Lookup,
    ) -> CommandResult<bool> {
        // Only public scalar projections can become predicates. Never branch on redacted nulls.
        let mut values = BTreeMap::new();
        when.validate(|key, _| {
            if key.starts_with("steps.") || key.starts_with("input.") {
                let value = self
                    .lookup(key)
                    .ok_or_else(|| Failure::failed("missing_result"))?;
                values.insert(key.to_owned(), value.into_public()?);
            }
            Ok::<_, Failure>(())
        })?;
        when.evaluate_with(|key| match values.get(key) {
            Some(Value::Bool(flag)) => Some(Fact::Bool(*flag)),
            Some(Value::String(text)) => Some(Fact::Text(text)),
            Some(_) => None,
            None => context.fact(key),
        })
        .ok_or_else(|| Failure::failed("condition_unavailable"))
    }

    /// Re-evaluate against a fresh snapshot after every completed step.
    pub fn advance<H: Host>(
        &mut self,
        context: &impl Lookup,
        host: &H,
        registry: &Registry<H>,
    ) -> CommandResult<Advance> {
        if self.call.cancellation().is_cancelled() {
            return Err(Failure::cancelled());
        }
        let command = &self.plan.command;
        while let Some(step) = command.steps.get(self.index) {
            if let Some(condition) = &self.plan.conditions[self.index]
                && !self.condition(condition, context)?
            {
                self.index += 1;
                continue;
            }
            let Some(live) = registry.definition(&step.command) else {
                if step.optional {
                    self.index += 1;
                    continue;
                }
                return Err(Failure::unavailable("unknown_command"));
            };
            if !self
                .registrations
                .get(&step.command)
                .is_some_and(|reg| reg.current(registry, &step.command))
            {
                // Revocation is never optional. A different implementation or signature
                // must not inherit the old step's risk or rollback classification.
                self.call.check(live)?;
                return Err(Failure::failed("changed_command"));
            }
            let mut call = self.call.sequence_step(live.target);
            if step.independent {
                call = call.independent_step();
            }
            return Ok(Advance::Invoke {
                id: step.command.clone(),
                args: self.assemble(&step.args)?,
                call: Box::new(call),
            });
        }
        let output = if command.output.is_empty() {
            GuardedValue::public(Value::Null)
        } else {
            self.assemble(&command.output)?
        };
        // Recheck the recipient now, even when the only secret came from a returned
        // field and the caller never supplied sensitive arguments to this command.
        output.expose(&self.call, host)?;
        Ok(Advance::Done(output))
    }

    /// The only recoverable failure is an unavailable optional command.
    pub fn accept(
        &mut self,
        result: CommandResult<GuardedValue>,
        host: &impl Host,
    ) -> CommandResult<()> {
        let step = self
            .plan
            .command
            .steps
            .get(self.index)
            .ok_or_else(|| Failure::failed("unexpected_result"))?;
        let completed = result.is_ok();
        match result {
            Ok(value) => {
                // A step can finish after its provider has disappeared or been replaced.
                // Check the producer before retaining its fields or dispatching the tail.
                let current = host.active_registry().is_some_and(|registry| {
                    self.registrations
                        .get(&step.command)
                        .is_some_and(|reg| reg.current(registry, &step.command))
                });
                if !current {
                    return Err(Failure::unavailable("changed_command"));
                }
                host.check_enabled(&self.plan.contracts[&step.command].id)?;
                if let Some(name) = &step.name {
                    self.results.insert(name.clone(), value);
                }
            }
            Err(failure) if step.optional && failure.status == Status::Unavailable => {}
            Err(failure) => return Err(failure),
        }
        self.index += 1;
        if completed {
            self.refresh_target(host)?;
        }
        Ok(())
    }
}
