//! Fast commands complete inline. Slow commands return a handle without borrowing the host.
use crate::{GuardedValue, Invocation};
use futures_channel::oneshot;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::Value;
use std::{
    future::poll_fn,
    marker::PhantomData,
    pin::pin,
    sync::{Arc, Mutex},
    time::Instant,
};

pub type CommandResult<R> = Result<R, Failure>;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    Running,
    Success,
    Failed,
    Cancelled,
    Unavailable,
    Denied,
}

/// The stable code is independent of localized UI feedback. Do not place argument values here.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Failure {
    pub status: Status,
    pub code: String,
    pub field: Option<String>,
}

impl Failure {
    pub fn field(mut self, name: &str) -> Self {
        self.field = Some(name.to_owned());
        self
    }
    pub fn failed(code: impl Into<String>) -> Self {
        Self {
            status: Status::Failed,
            code: code.into(),
            field: None,
        }
    }
    pub fn denied(code: impl Into<String>) -> Self {
        Self {
            status: Status::Denied,
            code: code.into(),
            field: None,
        }
    }
    pub fn unavailable(code: impl Into<String>) -> Self {
        Self {
            status: Status::Unavailable,
            code: code.into(),
            field: None,
        }
    }
    pub fn cancelled() -> Self {
        Self {
            status: Status::Cancelled,
            code: "cancelled".into(),
            field: None,
        }
    }
}

impl std::fmt::Display for Failure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.code)
    }
}

impl std::error::Error for Failure {}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Progress {
    pub completed: u64,
    pub total: Option<u64>,
}

struct Feedback {
    result: Option<(Instant, CommandResult<GuardedValue>)>,
    progress: Option<Progress>,
    observers: Vec<Box<dyn FnOnce(Status) + Send>>,
}

enum State {
    Ready(CommandResult<GuardedValue>),
    Pending {
        feedback: Arc<Mutex<Feedback>>,
        cancellation: crate::Cancellation,
        receiver: oneshot::Receiver<()>,
    },
}

fn status(result: &CommandResult<GuardedValue>) -> Status {
    result
        .as_ref()
        .map_or_else(|error| error.status, |_| Status::Success)
}

fn invalid_result() -> Failure {
    Failure::failed("invalid_result")
}

fn encode(value: impl Serialize) -> CommandResult<GuardedValue> {
    serde_json::to_value(value)
        .map(GuardedValue::public)
        .map_err(|_| invalid_result())
}

fn decode<R: DeserializeOwned>(value: GuardedValue) -> CommandResult<R> {
    serde_json::from_value(value.into_public()?).map_err(|_| invalid_result())
}

/// Owns the result. Dropping it does not cancel detached work.
pub struct Execution<R = Value> {
    state: State,
    output: PhantomData<fn() -> R>,
}

impl Execution {
    /// Return an explicitly assembled output without serializing its protected fields.
    pub fn guarded(value: GuardedValue) -> Self {
        Self {
            state: State::Ready(Ok(value)),
            output: PhantomData,
        }
    }
}

impl<R> Execution<R> {
    pub fn success(result: R) -> Self
    where
        R: Serialize,
    {
        Self::ready(Ok(result))
    }

    pub fn ready(result: CommandResult<R>) -> Self
    where
        R: Serialize,
    {
        Self {
            state: State::Ready(result.and_then(encode)),
            output: PhantomData,
        }
    }

    pub fn failure(failure: Failure) -> Self {
        Self {
            state: State::Ready(Err(failure)),
            output: PhantomData,
        }
    }

    pub(crate) fn check_result(mut self, invocation: &Invocation) -> Self {
        if let State::Ready(result) = self.state {
            self.state = State::Ready(invocation.checked_result(result));
        }
        self
    }

    pub(crate) fn cast<O>(self) -> Execution<O> {
        Execution {
            state: self.state,
            output: PhantomData,
        }
    }

    pub fn status(&self) -> Status {
        match &self.state {
            State::Ready(result) => status(result),
            State::Pending { feedback, .. } => feedback
                .lock()
                .unwrap()
                .result
                .as_ref()
                .map_or(Status::Running, |(_, result)| status(result)),
        }
    }

    /// Observe a terminal status without copying or consuming the protected result.
    /// Runs on the completing thread (or inline if already ready). Only enqueue work here.
    pub fn on_finish(&self, observe: impl FnOnce(Status) + Send + 'static) {
        let final_status = match &self.state {
            State::Ready(result) => status(result),
            State::Pending { feedback, .. } => {
                let mut feedback = feedback.lock().unwrap();
                let Some((_, result)) = &feedback.result else {
                    feedback.observers.push(Box::new(observe));
                    return;
                };
                status(result)
            }
        };
        observe(final_status);
    }

    pub fn progress(&self) -> Option<Progress> {
        match &self.state {
            State::Ready(_) => None,
            State::Pending { feedback, .. } => feedback.lock().unwrap().progress,
        }
    }

    /// Request cooperative cancellation of this chain. The worker acknowledges completion.
    pub fn cancel(&self) -> bool {
        match &self.state {
            State::Pending { cancellation, .. } if self.status() == Status::Running => {
                cancellation.cancel()
            }
            _ => false,
        }
    }

    /// Consume a synchronous result. For a command which may suspend use `wait` instead.
    pub fn into_ready(self) -> Option<CommandResult<R>>
    where
        R: DeserializeOwned,
    {
        self.into_guarded().map(|v| v.and_then(decode))
    }

    pub fn into_guarded(self) -> Option<CommandResult<GuardedValue>> {
        match self.state {
            State::Ready(result) => Some(result),
            State::Pending { feedback, .. } => feedback
                .lock()
                .unwrap()
                .result
                .take()
                .map(|(_, result)| result),
        }
    }

    pub async fn wait(self) -> CommandResult<R>
    where
        R: DeserializeOwned,
    {
        self.wait_guarded().await.and_then(decode)
    }

    pub async fn wait_guarded(self) -> CommandResult<GuardedValue> {
        match self.state {
            State::Ready(result) => result,
            State::Pending {
                receiver, feedback, ..
            } => {
                receiver
                    .await
                    .map_err(|_| Failure::failed("handler_dropped"))?;
                feedback
                    .lock()
                    .unwrap()
                    .result
                    .take()
                    .map(|(_, result)| result)
                    .ok_or_else(|| Failure::failed("handler_dropped"))?
            }
        }
    }

    /// A pending result is timely if published strictly before the deadline, even
    /// if the UI first polls after both events. The caller supplies a timer which
    /// wakes no earlier than that deadline and decides how to handle a timeout.
    pub async fn wait_guarded_before(
        self,
        deadline: Instant,
        timer: impl Future<Output = ()>,
    ) -> Option<CommandResult<GuardedValue>> {
        match self.state {
            State::Ready(result) => Some(result),
            State::Pending {
                mut receiver,
                feedback,
                ..
            } => {
                let mut timer = pin!(timer);
                poll_fn(|cx| {
                    if std::pin::Pin::new(&mut receiver).poll(cx).is_ready() {
                        return std::task::Poll::Ready(());
                    }
                    timer.as_mut().poll(cx)
                })
                .await;
                // Publication under this lock precedes the channel notification.
                let (at, result) = feedback.lock().unwrap().result.take()?;
                (at < deadline).then_some(result)
            }
        }
    }
}

/// Single-use producer. A dropped worker always wakes the caller with a terminal error.
pub struct Completion<R> {
    invocation: Invocation,
    feedback: Arc<Mutex<Feedback>>,
    sender: Option<oneshot::Sender<()>>,
    output: PhantomData<fn(R)>,
}

impl Invocation {
    /// Never publish free-form errors from a handler that can see sensitive fields.
    pub(crate) fn safe_failure(&self, failure: Failure) -> Failure {
        if self.guarded.is_none() && !self.result.is_sensitive() {
            return failure;
        }
        match failure.status {
            Status::Cancelled => Failure::cancelled(),
            Status::Denied => Failure::denied("sensitive_command_denied"),
            Status::Unavailable => Failure::unavailable("sensitive_command_unavailable"),
            _ => Failure::failed("sensitive_command_failed"),
        }
    }

    fn checked_result(&self, result: CommandResult<GuardedValue>) -> CommandResult<GuardedValue> {
        result
            .map_err(|error| self.safe_failure(error))
            .and_then(|value| value.check(&self.result))
    }

    pub fn pending<R>(&self) -> (Execution<R>, Completion<R>) {
        let (sender, receiver) = oneshot::channel();
        let feedback = Arc::new(Mutex::new(Feedback {
            result: None,
            progress: None,
            observers: Vec::new(),
        }));
        let state = State::Pending {
            cancellation: self.call.cancellation().clone(),
            feedback: feedback.clone(),
            receiver,
        };
        (
            Execution {
                state,
                output: PhantomData,
            },
            Completion {
                invocation: self.clone(),
                feedback,
                sender: Some(sender),
                output: PhantomData,
            },
        )
    }
}

impl Completion<Value> {
    pub fn finish_guarded(mut self, result: CommandResult<GuardedValue>) {
        // Cancellation hides a late value, but must not conceal an error from the
        // ensuing cleanup (for example, a version conflict during rollback).
        if result.is_ok() && self.is_cancelled() {
            self.send(Err(Failure::cancelled()));
        } else {
            self.send(result);
        }
    }
}

impl<R> Completion<R> {
    /// The original caller and target remain authoritative across every deferred phase.
    pub fn invocation(&self) -> &Invocation {
        &self.invocation
    }

    /// Delegate to a child which may commit a host document operation on this exact opening.
    pub fn delegate_document(&mut self) -> crate::Call {
        let target = self.invocation.target.clone();
        let call = &mut self.invocation.call;
        call.committed_document
            .get_or_insert_with(|| Arc::new(Mutex::new(target)));
        call.clone()
    }

    /// Adopt only the version acknowledged by the trusted child. Commit will still check
    /// the live host against that version and reject any subsequent unrelated edit.
    pub fn after_document_writes(mut self) -> Self {
        if let Some(receipt) = &self.invocation.call.committed_document {
            let target = receipt.lock().unwrap().clone();
            if self.invocation.target.document_identity() == target.document_identity() {
                self.invocation.target = target.clone();
                self.invocation.call.target = target;
            }
        }
        self
    }

    pub fn is_cancelled(&self) -> bool {
        self.invocation.call.cancellation().is_cancelled()
    }

    pub fn report(&self, progress: Progress) {
        self.feedback.lock().unwrap().progress = Some(progress);
    }

    /// Revalidate and mutate in a single host turn. Cancellation after the mutation starts
    /// cannot turn an already committed side effect into a cancelled result.
    pub fn commit<H: crate::Host>(
        mut self,
        host: &mut H,
        apply: impl FnOnce(&mut H, &Invocation) -> CommandResult<R>,
    ) where
        R: Serialize,
    {
        let result = self
            .invocation
            .revalidate(host)
            .and_then(|()| {
                host.with_history(&self.invocation, |host| apply(host, &self.invocation))
            })
            .and_then(encode);
        if result.is_ok() && self.invocation.call.committed_document.is_some() {
            self.invocation.record_document_write(host);
        }
        self.send(result);
    }

    /// Settle a computation that does not modify host state.
    pub fn finish(mut self, result: CommandResult<R>)
    where
        R: Serialize,
    {
        if self.is_cancelled() {
            self.send(Err(Failure::cancelled()));
        } else {
            self.send(result.and_then(encode));
        }
    }

    fn send(&mut self, result: CommandResult<GuardedValue>) {
        if let Some(sender) = self.sender.take() {
            let result = self.invocation.checked_result(result);
            // Publish status and result atomically before notifying the waiting task.
            let final_status = status(&result);
            let observers = {
                let mut feedback = self.feedback.lock().unwrap();
                feedback.result = Some((Instant::now(), result));
                std::mem::take(&mut feedback.observers)
            };
            let _ = sender.send(());
            for observe in observers {
                observe(final_status);
            }
        }
    }
}

impl<R> Drop for Completion<R> {
    fn drop(&mut self) {
        if self.sender.is_some() {
            let error = if self.is_cancelled() {
                Failure::cancelled()
            } else {
                Failure::failed("handler_dropped")
            };
            self.send(Err(error));
        }
    }
}
