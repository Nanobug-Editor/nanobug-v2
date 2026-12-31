use crate::definition::namespace;
use crate::{
    Call, CommandResult, Definition, Execution, Failure, GuardedValue, Host, Invocation, Ui,
};
use serde::{Serialize, de::DeserializeOwned};
use serde_json::Value;
use std::{any::TypeId, collections::BTreeMap, marker::PhantomData, sync::Arc};

/// A typed reference to an ID. A mismatched argument or result type is rejected before dispatch.
pub struct Command<A, R> {
    pub id: &'static str,
    types: PhantomData<fn(A) -> R>,
}

impl<A, R> Command<A, R> {
    pub const fn new(id: &'static str) -> Self {
        Self {
            id,
            types: PhantomData,
        }
    }
}

impl<A, R> Copy for Command<A, R> {}
impl<A, R> Clone for Command<A, R> {
    fn clone(&self) -> Self {
        *self
    }
}

type Check<H> = dyn Fn(&H, &Invocation, Value) -> CommandResult<()> + Send + Sync;
type Handler<H> =
    dyn for<'a, 'b> Fn(&mut H, Ui<'a, 'b, H>, &Invocation, Value) -> Execution + Send + Sync;

struct Entry<H: Host> {
    generation: Arc<()>,
    definition: Definition,
    signature: TypeId,
    available: Box<Check<H>>,
    run: Box<Handler<H>>,
}

/// Opaque identity for menus that must not silently invoke a replacement command.
/// Keeps only the generation token alive, never a handler or a plugin instance.
#[derive(Clone, Debug)]
pub struct Registration(Arc<()>);

impl Registration {
    pub fn current<H: Host>(&self, registry: &Registry<H>, id: &str) -> bool {
        registry
            .entry(id)
            .is_some_and(|entry| Arc::ptr_eq(&entry.generation, &self.0))
    }
}

/// A collection of commands with inexpensive, independent snapshots for per-host registrations.
pub struct Registry<H: Host> {
    entries: BTreeMap<String, Arc<Entry<H>>>,
    aliases: BTreeMap<String, String>,
    pub(crate) composites: BTreeMap<String, Arc<crate::composites::Published>>,
}

impl<H: Host> Clone for Registry<H> {
    fn clone(&self) -> Self {
        Self {
            entries: self.entries.clone(),
            aliases: self.aliases.clone(),
            composites: self.composites.clone(),
        }
    }
}

impl<H: Host> Default for Registry<H> {
    fn default() -> Self {
        Self::new()
    }
}

impl<H: Host> Registry<H> {
    pub fn new() -> Self {
        Self {
            entries: BTreeMap::new(),
            aliases: BTreeMap::new(),
            composites: BTreeMap::new(),
        }
    }

    fn entry(&self, id: &str) -> Option<&Entry<H>> {
        self.entries
            .get(self.aliases.get(id).map_or(id, String::as_str))
            .map(Arc::as_ref)
    }

    pub fn registration(&self, id: &str) -> Option<Registration> {
        self.entry(id)
            .map(|entry| Registration(entry.generation.clone()))
    }

    pub(crate) fn is_current(&self, id: &str, generation: &Arc<()>) -> bool {
        self.entries
            .get(id)
            .is_some_and(|entry| Arc::ptr_eq(&entry.generation, generation))
    }

    pub fn definitions(&self) -> impl Iterator<Item = &Definition> {
        self.entries.values().map(|entry| &entry.definition)
    }

    pub fn definition(&self, id: &str) -> Option<&Definition> {
        self.entry(id).map(|entry| &entry.definition)
    }

    /// Validate a stored partial argument object without resolving a target, invoking
    /// a handler, or including data in the error. Unknown IDs may occupy a key but
    /// new constants require a declaration. Omitting a secret allows a runtime prompt.
    pub fn validate_preset(&self, id: &str, args: &Value) -> CommandResult<()> {
        crate::definition::namespace(id)?;
        let Some(definition) = self.definition(id) else {
            return if args.as_object().is_some_and(|args| args.is_empty()) {
                Ok(())
            } else {
                Err(Failure::denied("unverified_arguments"))
            };
        };
        if definition
            .parameters
            .iter()
            .any(|p| p.kind.is_sensitive() && args.get(&p.name).is_some())
        {
            return Err(Failure::denied("sensitive_literal"));
        }
        definition.normalize(id, args.clone()).map(|_| ())
    }

    /// Evaluate a stored binding against this host even if the current pane cannot
    /// execute it. No target, permissions, consent or handler is acquired. The
    /// normalized options omit display-only captions and reject sensitive literals.
    pub fn review_preset(&self, id: &str, args: &Value) -> CommandResult<(crate::Review, Value)> {
        self.validate_preset(id, args)?;
        let def = self
            .definition(id)
            .ok_or_else(|| Failure::unavailable("unknown_command"))?;
        let mut options = def.normalize(id, args.clone())?;
        let review = crate::Review::classify(def, &options, Default::default(), Default::default());
        crate::interaction::remove_captions(&def.parameters, &mut options);
        Ok((review, options))
    }

    pub fn register<A, R>(
        &mut self,
        command: Command<A, R>,
        definition: Definition,
        available: impl Fn(&H, &Invocation, &A) -> CommandResult<()> + Send + Sync + 'static,
        handler: impl for<'a, 'b> Fn(&mut H, Ui<'a, 'b, H>, &Invocation, A) -> Execution<R>
        + Send
        + Sync
        + 'static,
    ) -> CommandResult<()>
    where
        A: DeserializeOwned + 'static,
        R: Serialize + 'static,
    {
        self.register_named(command.id, definition, available, handler)
    }

    /// Own the supplied ID and check the full definition before changing the registry.
    /// A plugin adapter must supply the authenticated owner and allowed sources.
    pub fn register_named<A, R>(
        &mut self,
        id: &str,
        mut definition: Definition,
        available: impl Fn(&H, &Invocation, &A) -> CommandResult<()> + Send + Sync + 'static,
        handler: impl for<'a, 'b> Fn(&mut H, Ui<'a, 'b, H>, &Invocation, A) -> Execution<R>
        + Send
        + Sync
        + 'static,
    ) -> CommandResult<()>
    where
        A: DeserializeOwned + 'static,
        R: Serialize + 'static,
    {
        definition.validate()?;
        let owner = namespace(id)?;
        if let crate::Owner::Plugin(namespace) = &definition.owner
            && owner != namespace
            && !owner
                .strip_prefix(namespace)
                .is_some_and(|s| s.starts_with('.'))
        {
            return Err(Failure::denied("owner_namespace"));
        }
        if self.entry(id).is_some() {
            return Err(Failure::failed("duplicate_id"));
        }
        let mut names = std::collections::BTreeSet::from([id]);
        for alias in &definition.aliases {
            if namespace(&alias.id)? != owner {
                return Err(Failure::failed("alias_namespace"));
            }
            if !names.insert(&alias.id) || self.entry(&alias.id).is_some() {
                return Err(Failure::failed("duplicate_id"));
            }
            if definition
                .parameters
                .iter()
                .any(|p| p.kind.is_sensitive() && alias.preset.get(&p.name).is_some())
            {
                return Err(Failure::failed("sensitive_literal"));
            }
            crate::schema::normalize_fields(
                &definition.parameters,
                &mut alias.preset.clone(),
                crate::schema::Mode::Preset,
            )?;
        }
        definition.id = id.into();
        for alias in &definition.aliases {
            self.aliases.insert(alias.id.clone(), definition.id.clone());
        }
        let available = Arc::new(available);
        let check = {
            let available = available.clone();
            move |host: &H, invocation: &Invocation, args| {
                let args = serde_json::from_value(args)
                    .map_err(|_| Failure::failed("invalid_arguments"))?;
                available(host, invocation, &args).map_err(|error| invocation.safe_failure(error))
            }
        };
        let aggregate = definition.aggregate;
        let run = move |host: &mut H, ui: Ui<'_, '_, H>, invocation: &Invocation, args| {
            let Ok(args) = serde_json::from_value(args) else {
                return Execution::failure(Failure::failed("invalid_arguments"));
            };
            if let Err(error) = available(host, invocation, &args) {
                return Execution::failure(error);
            }
            // Plans describe the combined history. Only the actual edits acquire groups:
            // holding a history frame across children would swallow explicit boundaries.
            if aggregate {
                handler(host, ui, invocation, args).cast()
            } else {
                host.with_history(invocation, |host| handler(host, ui, invocation, args))
                    .cast()
            }
        };
        self.entries.insert(
            id.into(),
            Arc::new(Entry {
                definition,
                generation: Arc::new(()),
                signature: TypeId::of::<(A, R)>(),
                available: Box::new(check),
                run: Box::new(run),
            }),
        );
        Ok(())
    }

    /// Remove a canonical ID together with all of its aliases.
    pub fn unregister(&mut self, id: &str) -> Option<Definition> {
        let definition = self.entries.remove(id)?.definition.clone();
        self.composites.remove(id);
        for alias in &definition.aliases {
            self.aliases.remove(&alias.id);
        }
        Some(definition)
    }

    pub fn invoke<A: Serialize + 'static, R: 'static>(
        &self,
        command: Command<A, R>,
        args: A,
        call: Call,
        host: &mut H,
        ui: Ui<'_, '_, H>,
    ) -> Execution<R> {
        if self
            .entry(command.id)
            .is_some_and(|e| e.signature != TypeId::of::<(A, R)>())
        {
            return Execution::failure(Failure::failed("signature_mismatch"));
        }
        match serde_json::to_value(args) {
            Ok(args) => self.execute(command.id, args, call, host, ui).cast(),
            Err(_) => Execution::failure(Failure::failed("invalid_arguments")),
        }
    }

    /// Return normalized risk and missing arguments without changing the host.
    pub fn review(
        &self,
        id: &str,
        args: &Value,
        call: &Call,
        host: &H,
    ) -> CommandResult<crate::Review> {
        let (entry, invocation, args) = self.resolve(
            id,
            GuardedValue::public(args.clone()),
            call.clone(),
            host,
            false,
        )?;
        let review = crate::Review::new(&entry.definition, &args, &invocation);
        if review.missing.is_empty() {
            (entry.available)(host, &invocation, args)?;
        }
        Ok(review)
    }

    /// Query and execution both consult cached host state. Queries never receive a mutable host or UI.
    pub fn available(&self, id: &str, args: &Value, call: &Call, host: &H) -> CommandResult<()> {
        self.capture(id, args, call, host).map(|_| ())
    }

    /// Freeze the target for a menu, confirmation or queued operation. Execution still rechecks it.
    pub fn capture(&self, id: &str, args: &Value, call: &Call, host: &H) -> CommandResult<Call> {
        let (entry, invocation, args) = self.resolve(
            id,
            GuardedValue::public(args.clone()),
            call.clone(),
            host,
            false,
        )?;
        let review = crate::Review::new(&entry.definition, &args, &invocation);
        review.check(&invocation.call, host)?;
        if review.missing.is_empty() {
            (entry.available)(host, &invocation, args)?;
        }
        Ok(invocation.call)
    }

    fn resolve(
        &self,
        id: &str,
        mut args: GuardedValue,
        mut call: Call,
        host: &H,
        dispatch: bool,
    ) -> CommandResult<(&Entry<H>, Invocation, Value)> {
        let command_line = call.command_line_for(id, dispatch);
        let entry = self
            .entry(id)
            .ok_or_else(|| Failure::unavailable("unknown_command"))?;
        let definition = &entry.definition;
        call.check(definition)?;
        call.check_registrations(host, Some(self))?;
        host.check_enabled(&definition.id)?;
        args.data = definition.normalize(id, args.data.take())?;
        let target = host.resolve(definition.target, call.target())?;
        let call = call.with_initial_target(target.clone());
        args.verify_inputs(definition, &call, host)?;
        let (args, guarded) = if args.is_sensitive() {
            (args.redacted(), Some(Arc::new(args)))
        } else {
            (args.data.take(), None)
        };
        let invocation = Invocation {
            command_line: command_line
                && id == definition.id
                && definition.owner == crate::Owner::Host,
            owner: definition.owner.clone(),
            guarded,
            call,
            target,
            id: definition.id.clone(),
            result: definition.result.clone(),
            kind: definition.target,
            history: definition.history.clone(),
        };
        Ok((entry, invocation, args))
    }

    pub fn execute(
        &self,
        id: &str,
        args: Value,
        call: Call,
        host: &mut H,
        ui: Ui<'_, '_, H>,
    ) -> Execution {
        self.execute_guarded(id, GuardedValue::public(args), call, host, ui)
    }

    pub fn execute_guarded(
        &self,
        id: &str,
        args: GuardedValue,
        call: Call,
        host: &mut H,
        ui: Ui<'_, '_, H>,
    ) -> Execution {
        self.dispatch(id, args, call, host, ui, None)
    }

    pub(crate) fn dispatch(
        &self,
        id: &str,
        args: GuardedValue,
        call: Call,
        host: &mut H,
        ui: Ui<'_, '_, H>,
        approved: Option<crate::interaction::Consent>,
    ) -> Execution {
        match self.resolve(id, args, call, host, true) {
            Ok((entry, mut invocation, args)) => {
                let review = crate::Review::new(&entry.definition, &args, &invocation);
                if let Err(error) = review.check(&invocation.call, host) {
                    return Execution::failure(error);
                }
                if !review.missing.is_empty() {
                    return host.interact(
                        crate::Interaction {
                            generation: entry.generation.clone(),
                            invocation,
                            args,
                            review,
                            consent: None,
                        },
                        ui,
                    );
                }
                match review.risk {
                    crate::Risk::High if !entry.definition.aggregate => {
                        if let Err(error) = (entry.available)(host, &invocation, args.clone()) {
                            return Execution::failure(error);
                        }
                        let consent = crate::interaction::Consent::new(
                            &entry.definition,
                            &review,
                            &args,
                            invocation.is_command_line(),
                        );
                        let confirmations = if entry.definition.confirm_each_time {
                            None
                        } else {
                            host.confirmations()
                        };
                        if let Some(approval) = approved {
                            if approval != consent {
                                return Execution::failure(Failure::unavailable("changed_command"));
                            }
                            if let Some(confirmed) = confirmations {
                                confirmed.remember(consent);
                            }
                        } else if !confirmations.is_some_and(|cache| cache.contains(&consent)) {
                            return host.interact(
                                crate::Interaction {
                                    generation: entry.generation.clone(),
                                    invocation,
                                    args,
                                    review,
                                    consent: Some(consent),
                                },
                                ui,
                            );
                        }
                    }
                    _ if approved.is_some() => {
                        return Execution::failure(Failure::unavailable("changed_command"));
                    }
                    _ => {}
                }
                if entry.definition.aggregate
                    || (invocation.guarded.is_some() && host.active_registry().is_some())
                {
                    invocation.call.registrations.push((
                        invocation.id.clone(),
                        Registration(entry.generation.clone()),
                    ));
                }
                let result = (entry.run)(host, ui, &invocation, args).check_result(&invocation);
                // A parameter prompt can resume a synchronous edit on a later UI turn.
                // Publish its exact version before returning control to the waiting chain.
                if invocation.call.committed_document.is_some()
                    && result.status() == crate::Status::Success
                {
                    if entry.definition.navigates {
                        invocation.record_navigation(host);
                    }
                    invocation.record_document_write(host);
                }
                result
            }
            Err(error) => Execution::failure(error),
        }
    }
}
