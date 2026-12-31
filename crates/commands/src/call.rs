//! A target is a set of constraints. A missing identifier may be resolved once by the host.
use crate::{Call, CommandResult, Failure};
use serde::{Deserialize, Serialize};
use std::ops::Range;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TargetKind {
    Global,
    Project,
    Pane,
    Document,
    /// A loaded file, including session-retained documents with no visible pane.
    File,
    /// Resolve the actual input owner and retain that focus for execution.
    Focused,
    /// The Explorer selection (including its own context menu) or one picker opening.
    FileSelection,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FocusTarget {
    Editor,
    Manager,
    FilePicker {
        session: u64,
    },
    /// A decision about the bytes displayed by one disk-check session.
    FileConflict {
        session: u64,
    },
    /// Read-only focused file in the picker. Never resolves to the source document.
    FilePreview,
    /// A local editor inside a native panel. Saving still requires a NativeDocument grant.
    NativeEditor,
    /// A host-issued editing grant. Replacing the panel invalidates its write.
    NativeDocument {
        handle: u64,
        generation: u64,
    },
}

/// UTF-8 byte coordinates. A rectangular selection is defined by its anchor and caret.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Selection {
    Caret(usize),
    Text { cursor: usize, range: Range<usize> },
    Lines { cursor: usize, range: Range<usize> },
    Block { cursor: usize, anchor: usize },
}

/// Project, pane and buffer IDs are identities, never indices in a mutable list.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Target {
    pub project: Option<u64>,
    pub focus: Option<FocusTarget>,
    pub pane: Option<usize>,
    pub buffer: Option<u64>,
    pub buffer_number: Option<u64>,
    pub opening: Option<u64>,
    pub revision: Option<u64>,
    pub save_generation: Option<u64>,
    pub selection: Option<Selection>,
}

impl Target {
    pub(crate) fn document_identity(&self) -> Self {
        Self {
            revision: None,
            save_generation: None,
            selection: None,
            ..self.clone()
        }
    }
}

impl Call {
    /// An explicit constraint stays pinned across the whole chain.
    pub fn with_target(mut self, target: Target) -> Self {
        self.target_explicit |= target != Target::default();
        self.with_initial_target(target)
    }

    /// Bind the host's entry snapshot (for example, before opening the palette).
    /// Only an acknowledged navigation can move an unpinned invocation from here.
    pub fn with_initial_target(mut self, target: Target) -> Self {
        self.target = target;
        self
    }

    pub fn target(&self) -> &Target {
        &self.target
    }

    /// Was a target constraint supplied by the caller, rather than resolved by the host?
    pub fn has_explicit_target(&self) -> bool {
        self.target_explicit
    }
}

#[derive(Clone, Debug)]
pub struct Invocation {
    pub id: String,
    pub(crate) command_line: bool,
    pub(crate) result: crate::Type,
    pub(crate) owner: crate::Owner,
    pub(crate) guarded: Option<std::sync::Arc<crate::GuardedValue>>,
    pub(crate) kind: TargetKind,
    pub history: crate::History,
    pub call: Call,
    pub target: Target,
}

impl Invocation {
    /// The host parser supplied command-line operands for this handler only.
    pub fn is_command_line(&self) -> bool {
        self.command_line
    }

    pub(crate) fn record_navigation(&self, host: &impl Host) {
        if self.owner != crate::Owner::Host || !self.call.can_follow_navigation() {
            return;
        }
        if let Some(receipt) = &self.call.committed_document
            && let Ok(after) = host.resolve(
                TargetKind::Document,
                &Target {
                    focus: self.target.focus,
                    ..Target::default()
                },
            )
            && after.project == self.target.project
            && after.opening.is_some()
        {
            let mut current = receipt.lock().unwrap();
            if *current == self.target {
                *current = after;
            }
        }
    }

    /// Sensitive fields are null in ordinary handler arguments and available here only in memory.
    pub fn guarded_inputs(&self) -> Option<&crate::GuardedValue> {
        self.guarded.as_deref()
    }

    /// Publish the exact version produced by this host operation, before any other task runs.
    /// A guest cannot attest a version or replace the project, buffer, opening or focus.
    pub fn record_document_write(&self, host: &impl Host) {
        let Some(receipt) = &self.call.committed_document else {
            return;
        };
        let target = self.target.document_identity();
        if target.opening.is_some()
            && let Ok(mut after) = host.resolve(self.kind, &target)
        {
            let mut committed = receipt.lock().unwrap();
            if self.target == *committed {
                if self.call.target_explicit && after.revision == self.target.revision {
                    after.selection.clone_from(&self.target.selection);
                }
                *committed = after;
            }
        }
    }

    /// Recheck a deferred write on the owning thread, without adopting the current focus.
    pub fn revalidate(&self, host: &impl Host) -> CommandResult<()> {
        if self.call.cancellation().is_cancelled() {
            return Err(Failure::cancelled());
        }
        self.call
            .check_registrations(host, host.active_registry())?;
        if let Some(args) = &self.guarded {
            args.verify_receiver(&self.owner, &self.call, host)?;
        }
        if host.resolve(self.kind, &self.target)? != self.target {
            return Err(Failure::unavailable("stale_target"));
        }
        Ok(())
    }
}

/// The resolver must only read in-memory state. An explicit constraint that no longer matches
/// is an error, never an instruction to substitute a newly focused project, pane or document.
pub trait Host: Sized + 'static {
    type Surface;
    type Context<'cx>;
    /// Wrap the actual write, including an asynchronous commit, never the time spent waiting.
    fn with_history<R>(&mut self, _: &Invocation, run: impl FnOnce(&mut Self) -> R) -> R {
        run(self)
    }
    fn resolve(&self, kind: TargetKind, request: &Target) -> CommandResult<Target>;

    /// Delegated writes and protected delivery require current registrations.
    /// A stateless host without a live catalog cannot attest to that identity.
    fn active_registry(&self) -> Option<&crate::Registry<Self>> {
        None
    }

    /// Reject disabled commands before target resolution, prompts or dispatch.
    fn check_enabled(&self, _id: &str) -> CommandResult<()> {
        Ok(())
    }

    /// The recipient's identity and current grants come from the host, never a command manifest.
    fn sensitive_access(&self, owner: &crate::Owner, _permission: &str, _target: &Target) -> bool {
        !matches!(owner, crate::Owner::Plugin(_))
    }

    /// Workspace-local memory only. A headless host never remembers approvals.
    fn confirmations(&mut self) -> Option<&mut crate::Confirmations> {
        None
    }

    fn interact(&mut self, request: crate::Interaction, _ui: Ui<'_, '_, Self>) -> crate::Execution {
        crate::Execution::failure(request.review().missing.first().map_or_else(
            || Failure::denied("confirmation_required"),
            |field| Failure::failed("missing_parameter").field(&field.name),
        ))
    }
}

/// The host lends its view and event context for the duration of dispatch only.
pub struct Ui<'a, 'cx, H: Host> {
    pub window: &'a mut H::Surface,
    pub cx: &'a mut H::Context<'cx>,
}

impl<'a, 'cx, H: Host> Ui<'a, 'cx, H> {
    pub fn new(window: &'a mut H::Surface, cx: &'a mut H::Context<'cx>) -> Self {
        Self { window, cx }
    }
}

/// Stateless commands can run without a workspace or an executor.
impl Host for () {
    type Surface = ();
    type Context<'cx> = ();
    fn resolve(&self, kind: TargetKind, request: &Target) -> CommandResult<Target> {
        if kind != TargetKind::Global || request != &Target::default() {
            return Err(Failure::unavailable("invalid_target"));
        }
        Ok(request.clone())
    }
}
