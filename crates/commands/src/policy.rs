//! Only a host adapter creates a caller. Neither JSON arguments nor bindings can set it.
use crate::{CommandResult, Definition, Failure, Target};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, AtomicU64, Ordering},
};

#[derive(Default, Debug)]
struct CancellationState {
    cancelled: AtomicBool,
    waiting: Mutex<Vec<futures_channel::oneshot::Sender<()>>>,
}

#[derive(Clone, Default, Debug)]
pub struct Cancellation(Arc<CancellationState>);

impl Cancellation {
    /// True only for work delegated from this exact request, never a matching command ID.
    pub fn same_request(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }

    pub fn cancel(&self) -> bool {
        if self.0.cancelled.swap(true, Ordering::AcqRel) {
            return false;
        }
        let waiting = std::mem::take(&mut *self.0.waiting.lock().unwrap());
        for sender in waiting {
            let _ = sender.send(());
        }
        true
    }
    pub fn is_cancelled(&self) -> bool {
        self.0.cancelled.load(Ordering::Acquire)
    }

    /// Passive consumers such as a modal prompt can release the chain without a polling timer.
    pub async fn cancelled(&self) {
        let (sender, receiver) = futures_channel::oneshot::channel();
        {
            let mut waiting = self.0.waiting.lock().unwrap();
            if self.is_cancelled() {
                return;
            }
            waiting.retain(|sender| !sender.is_canceled());
            waiting.push(sender);
        }
        let _ = receiver.await;
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    Keyboard,
    Pointer,
    Menu,
    Palette,
    Direct,
    Vim,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Origin {
    User(Source),
    Macro,
    Plugin(String),
    Background,
    Composite(String),
}

impl Origin {
    fn kind(&self) -> OriginKind {
        match self {
            Self::User(_) => OriginKind::User,
            Self::Macro => OriginKind::Macro,
            Self::Plugin(_) => OriginKind::Plugin,
            Self::Background => OriginKind::Background,
            Self::Composite(_) => OriginKind::Composite,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OriginKind {
    User,
    Macro,
    Plugin,
    Background,
    Composite,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Owner {
    Host,
    Plugin(String),
    Composite(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Visibility {
    Internal,
    User,
    /// Host workflows and this command's own plugin, subject to the source list.
    Workspace,
    Public,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Repeat {
    Never,
    Allowed,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum History {
    None,
    Undoable(String),
    Conditional(String),
    Irreversible,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Risk {
    #[default]
    Unknown,
    Low,
    Medium,
    High,
}

/// Identity shared by nested macro and composite edits, never supplied in command arguments.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HistoryId(u64);

impl HistoryId {
    fn next() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        Self(NEXT.fetch_add(1, Ordering::Relaxed))
    }
}

#[derive(Debug)]
struct CommandLine {
    id: String,
    dispatched: AtomicBool,
}

/// User ingress is trusted. Other entry points must receive explicit host-issued grants.
/// Every member of the delegation chain is checked, including the original requester.
#[derive(Clone, Debug)]
pub struct Call {
    origin: Origin,
    delegates: Vec<Origin>,
    /// A pending call cannot outlive its delegating sequences or protected recipient.
    pub(crate) registrations: Vec<(String, crate::Registration)>,
    grants: Option<BTreeSet<String>>,
    held: bool,
    command_line: Option<Arc<CommandLine>>,
    history_id: HistoryId,
    pub(crate) rollback_active: bool,
    pub(crate) target_explicit: bool,
    document_sequence: bool,
    cancellation: Cancellation,
    pub(crate) target: Target,
    /// A trusted adapter can track its own delegated document commits, never supplied by JSON.
    pub(crate) committed_document: Option<Arc<Mutex<Target>>>,
}

impl Call {
    fn new(origin: Origin, grants: Option<BTreeSet<String>>) -> Self {
        Self {
            origin,
            delegates: vec![],
            registrations: vec![],
            grants,
            held: false,
            command_line: None,
            history_id: HistoryId::next(),
            rollback_active: false,
            target_explicit: false,
            document_sequence: false,
            cancellation: Cancellation::default(),
            target: Target::default(),
            committed_document: None,
        }
    }

    pub fn user(source: Source) -> Self {
        Self::new(Origin::User(source), None)
    }

    /// Mark the syntax of one host parser's operands, without changing the
    /// actual caller, cancellation, history, target or permissions. Copies
    /// share the single dispatch. A delegate always supplies its own syntax.
    pub fn with_command_line(mut self, id: &str) -> Self {
        self.command_line = Some(Arc::new(CommandLine {
            id: id.to_owned(),
            dispatched: AtomicBool::new(false),
        }));
        self
    }

    pub(crate) fn command_line_for(&mut self, id: &str, dispatch: bool) -> bool {
        if dispatch {
            self.command_line
                .take()
                .is_some_and(|line| !line.dispatched.swap(true, Ordering::AcqRel) && line.id == id)
        } else {
            self.command_line
                .as_ref()
                .is_some_and(|line| !line.dispatched.load(Ordering::Acquire) && line.id == id)
        }
    }

    pub fn restricted(origin: Origin, grants: impl IntoIterator<Item = impl Into<String>>) -> Self {
        Self::new(origin, Some(grants.into_iter().map(Into::into).collect()))
    }

    pub fn plugin(
        id: impl Into<String>,
        grants: impl IntoIterator<Item = impl Into<String>>,
    ) -> Self {
        Self::restricted(Origin::Plugin(id.into()), grants)
    }

    pub fn background(grants: impl IntoIterator<Item = impl Into<String>>) -> Self {
        Self::restricted(Origin::Background, grants)
    }

    /// Retain the root identity and intersect new grants with all prior authority.
    pub fn child(
        &self,
        delegate: Origin,
        grants: impl IntoIterator<Item = impl Into<String>>,
    ) -> Self {
        let mut call = self.clone();
        call.command_line = None;
        call.grants = Some(
            grants
                .into_iter()
                .map(Into::into)
                .filter(|g| self.permits(g))
                .collect(),
        );
        call.delegates.push(delegate);
        call
    }

    /// Delegate to a host-managed sequence without changing the original grant set.
    pub(crate) fn composite(&self, id: &str) -> Self {
        self.sequence(Origin::Composite(id.to_owned()))
    }

    /// A register may call only commands that all its actual callers can run.
    pub fn macro_playback(&self) -> Self {
        self.sequence(Origin::Macro)
    }

    /// The regular keyboard's recorded Ex draft may be submitted only by that user.
    /// A delegated or grant-limited request cannot act as a trusted script author.
    pub fn user_macro(&self) -> bool {
        self.grants.is_none()
            && matches!(self.origin, Origin::User(_))
            && matches!(self.delegates.as_slice(), [Origin::Macro])
    }

    fn sequence(&self, origin: Origin) -> Self {
        let mut child = self.clone();
        child.command_line = None;
        child.delegates.push(origin);
        child.track_document_sequence();
        child
    }

    /// Host-managed scripts follow the same acknowledged navigation as a macro,
    /// without inventing a new caller or changing the granularity of undo.
    pub fn track_document_sequence(&mut self) {
        if self.target.opening.is_some() {
            self.document_sequence = true;
            self.committed_document
                .get_or_insert_with(|| Arc::new(Mutex::new(self.target.clone())));
        }
    }

    /// Advance only to a document version attested by a host operation on this chain.
    /// Global steps have no authority to confirm writes for a document.
    pub fn advance_document(
        &mut self,
        host: &impl crate::Host,
        kind: Option<crate::TargetKind>,
    ) -> CommandResult<()> {
        let Some(receipt) = &self.committed_document else {
            return Ok(());
        };
        let expected = receipt.lock().unwrap().clone();
        if expected.document_identity() != self.target.document_identity()
            && (!self.can_follow_navigation() || expected.project != self.target.project)
        {
            return Err(Failure::unavailable("stale_target"));
        }
        if let Some(kind) = kind
            && host.resolve(kind, &expected)? != expected
        {
            return Err(Failure::unavailable("stale_target"));
        }
        self.target = expected;
        Ok(())
    }

    pub fn sequence_step(&self, target: crate::TargetKind) -> Self {
        let mut call = self.clone();
        call.command_line = None;
        if target == crate::TargetKind::Global {
            call.target = Target::default();
            call.committed_document = None;
            call.document_sequence = false;
        }
        call
    }

    pub(crate) fn can_follow_navigation(&self) -> bool {
        !self.target_explicit
            && self.document_sequence
            && self
                .chain()
                .all(|origin| !matches!(origin, Origin::Plugin(_) | Origin::Background))
    }

    /// The outermost caller and all delegates must be interactive. A plugin or a background
    /// operation cannot acquire user authority by appending a trusted-looking delegate.
    pub fn interactive(&self) -> bool {
        matches!(self.origin, Origin::User(_) | Origin::Macro)
            && self.chain().all(|origin| {
                !matches!(
                    origin,
                    Origin::Plugin(_) | Origin::Background | Origin::User(Source::Direct)
                )
            })
    }

    pub fn origin(&self) -> &Origin {
        &self.origin
    }

    /// The root and nested calls share one document group, across synchronous and deferred writes.
    pub fn history_id(&self) -> Option<HistoryId> {
        self.chain()
            .any(|origin| matches!(origin, Origin::Macro | Origin::Composite(_)))
            .then_some(self.history_id)
    }

    /// Fork the edit group for one step without changing its origin, cancellation or authority.
    pub fn independent_step(mut self) -> Self {
        self.history_id = HistoryId::next();
        self
    }

    pub fn chain(&self) -> impl Iterator<Item = &Origin> {
        std::iter::once(&self.origin).chain(&self.delegates)
    }

    pub fn held(mut self) -> Self {
        self.held = true;
        self
    }

    /// A focus-specific history can be stricter than the command's general repeat policy.
    pub fn is_held(&self) -> bool {
        self.held
    }

    pub fn cancellation(&self) -> &Cancellation {
        &self.cancellation
    }

    pub fn permits(&self, permission: &str) -> bool {
        self.grants
            .as_ref()
            .is_none_or(|grants| grants.contains(permission))
    }

    pub(crate) fn check_registrations<H: crate::Host>(
        &self,
        host: &H,
        registry: Option<&crate::Registry<H>>,
    ) -> CommandResult<()> {
        for (id, registration) in &self.registrations {
            if !registry.is_some_and(|r| registration.current(r, id)) {
                return Err(Failure::unavailable("changed_command"));
            }
            host.check_enabled(id)?;
        }
        Ok(())
    }

    pub(crate) fn check(&self, definition: &Definition) -> CommandResult<()> {
        if self.cancellation.is_cancelled() {
            return Err(Failure::cancelled());
        }
        for origin in self.chain() {
            if !definition.sources.contains(&origin.kind()) {
                return Err(Failure::denied("source_denied"));
            }
            let visible = match definition.visibility {
                Visibility::Public => true,
                Visibility::Workspace => match origin {
                    Origin::Plugin(caller) => {
                        matches!(&definition.owner, Owner::Plugin(owner) if caller == owner)
                    }
                    _ => true,
                },
                Visibility::User => matches!(
                    origin,
                    Origin::User(_) | Origin::Macro | Origin::Composite(_)
                ),
                Visibility::Internal => match (&definition.owner, origin) {
                    (Owner::Host, Origin::Background) => true,
                    (Owner::Plugin(owner), Origin::Plugin(caller))
                    | (Owner::Composite(owner), Origin::Composite(caller)) => owner == caller,
                    // A trusted root may enter its delegate's internal helpers. Each plugin
                    // hop above must still match the owner, so a peer can never follow it.
                    (Owner::Plugin(owner), _) => matches!(
                        self.chain().last(), Some(Origin::Plugin(delegate)) if owner == delegate
                    ),
                    _ => false,
                },
            };
            if !visible {
                return Err(Failure::denied("not_visible"));
            }
        }
        if definition.permissions.iter().any(|p| !self.permits(p)) {
            return Err(Failure::denied("permission_denied"));
        }
        if self.held && definition.repeat != Repeat::Allowed {
            return Err(Failure::unavailable("repeat_disabled"));
        }
        Ok(())
    }
}
