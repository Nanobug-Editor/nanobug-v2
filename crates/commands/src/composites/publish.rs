//! A sequence keeps its identity only while its recipe and every direct delegate survive.
use super::*;
use crate::{Execution, Registration, Ui};
use serde_json::Value;
use std::sync::Arc;

pub(crate) struct Published {
    plan: Arc<Plan>,
    dependencies: BTreeMap<String, Registration>,
}

impl<H: Host> Registry<H> {
    /// A plugin replacement can make the saved catalog fail type checking. Retain the
    /// last valid local registrations, excluding all callers of any retired delegate.
    pub fn retire_stale_composites(&mut self) {
        let mut callers = BTreeMap::<&str, Vec<&str>>::new();
        let mut invalid = Vec::new();
        for (id, published) in &self.composites {
            for (name, dependency) in &published.dependencies {
                if !dependency.current(self, name) {
                    invalid.push(id.as_str());
                } else if self.composites.contains_key(name) {
                    callers.entry(name).or_default().push(id);
                }
            }
        }
        let mut retired = BTreeSet::new();
        while let Some(id) = invalid.pop() {
            if retired.insert(id.to_owned()) {
                invalid.extend(callers.remove(id).unwrap_or_default());
            }
        }
        for id in retired {
            self.unregister(&id);
        }
    }

    /// Build an independent snapshot. Walking leaves first propagates a changed registration
    /// through nested callers without interrupting a prompt in an unrelated sequence.
    pub fn with_composites(
        &self,
        catalog: &Catalog,
        drive: fn(&mut H, &Arc<Plan>, &Invocation, Value, Ui<'_, '_, H>) -> Execution,
    ) -> CommandResult<Self> {
        let plans = catalog.compile_dependencies_first(self)?;
        let mut next = self.clone();
        let mut obsolete = self.composites.keys().collect::<BTreeSet<_>>();
        for (_, plan) in plans {
            let id = &plan.command.id;
            obsolete.remove(id);
            if self.composites.get(id).is_some_and(|old| {
                old.plan.command == plan.command
                    && old
                        .dependencies
                        .iter()
                        .all(|(name, registration)| registration.current(&next, name))
            }) {
                continue;
            }
            next.unregister(id);
            let dependencies = plan
                .contracts
                .keys()
                .map(|name| {
                    next.registration(name)
                        .map(|registration| (name.clone(), registration))
                        .ok_or_else(|| Failure::unavailable("changed_command"))
                })
                .collect::<CommandResult<_>>()?;
            let id = id.clone();
            let plan = Arc::new(plan);
            next.composites.insert(
                id.clone(),
                Arc::new(Published {
                    plan: plan.clone(),
                    dependencies,
                }),
            );
            next.register_named::<Value, Value>(
                &id,
                plan.definition.clone(),
                |_, _, _| Ok(()),
                move |host, ui, invocation, args| drive(host, &plan, invocation, args, ui),
            )?;
        }
        for id in obsolete {
            next.unregister(id);
        }
        Ok(next)
    }
}
