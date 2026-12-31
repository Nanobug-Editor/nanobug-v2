//! Typed commands independent of key bindings, editor models and UI frameworks.

mod call;
pub mod composites;
mod declaration;
mod definition;
mod execution;
mod guarded;
mod interaction;
mod policy;
mod registry;
mod review;
mod schema;

pub use call::{FocusTarget, Host, Invocation, Selection, Target, TargetKind, Ui};
pub use definition::{Alias, Definition};
pub use execution::{CommandResult, Completion, Execution, Failure, Progress, Status};
pub use guarded::GuardedValue;
pub use interaction::{Confirmations, Interaction};
pub use policy::{
    Call, Cancellation, History, HistoryId, Origin, OriginKind, Owner, Repeat, Risk, Source,
    Visibility,
};
pub use registry::{Command, Registration, Registry};
pub use review::{Missing, Review};
pub use schema::{NoArgs, Parameter, Type};
