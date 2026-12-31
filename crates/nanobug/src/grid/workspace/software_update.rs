//! One explicit action per step. A download cannot close the workspace on its own.
use super::{CloseTarget, Workspace};
use crate::grid::windows::vim_menu::UpdateCaption;
use crate::{
    grid::render::MessageLevel,
    software_update::{self, Check, Offer, Prepared},
};
use gpui::{Context, Window};
use nanobug::{
    commands::{
        Call, CommandResult, Definition, Execution, Failure, History, Invocation, OriginKind,
        Parameter, Risk, TargetKind, Type,
    },
    i18n,
};
use serde_json::json;

#[derive(serde::Deserialize)]
struct Step {
    version: Option<String>,
}

pub(super) fn register_commands(
    registry: &mut super::command_bus::HostRegistry,
) -> CommandResult<()> {
    for (id, name, risk) in [
        ("update.check", "shell_commands.check", Risk::Low),
        ("update.download", "shell_commands.download", Risk::Medium),
        ("update.restart", "shell_commands.install", Risk::High),
    ] {
        let mut definition = Definition::new(name, TargetKind::Global)
            .permission(id)
            .sources([OriginKind::User])
            .risk(risk)
            .parameter(Parameter::new("version", Type::String).optional());
        if id != "update.check" {
            definition = definition.history(History::Irreversible);
        }
        if id == "update.restart" {
            // A cancelled save can leave the verified package in place. Consent belonged
            // to that one close attempt and must never carry over to a subsequent restart.
            definition = definition.confirm_each_time();
        }
        registry.register_named::<Step, ()>(
            id,
            definition,
            move |ws, request, step| {
                if request.call.chain().count() != 1
                    || ws.shortcut_modal().is_some()
                    || !ws.software_update.caption().is_some_and(|caption| {
                        caption.action.is_some_and(|(current, version)| {
                            current == id
                                && step
                                    .version
                                    .as_ref()
                                    .is_none_or(|expected| *expected == version)
                        })
                    })
                {
                    return Err(Failure::unavailable("update_step_unavailable"));
                }
                Ok(())
            },
            |ws, ui, request, _| ws.activate_update(request, ui.window, ui.cx),
        )?;
    }
    Ok(())
}

#[derive(Default)]
pub(super) enum State {
    #[default]
    Idle,
    Checking,
    Available(Offer),
    Downloading,
    Ready(Prepared),
}

impl State {
    pub(super) fn caption(&self) -> Option<UpdateCaption> {
        if !cfg!(all(windows, target_arch = "x86_64")) {
            return None;
        }
        let (key, version, command) = match self {
            Self::Idle => (
                "updates.check",
                env!("CARGO_PKG_VERSION").to_owned(),
                Some("update.check"),
            ),
            Self::Checking => ("updates.checking", String::new(), None),
            Self::Available(offer) => (
                "updates.download",
                offer.version.to_string(),
                Some("update.download"),
            ),
            Self::Downloading => ("updates.downloading", String::new(), None),
            Self::Ready(package) => (
                "updates.restart",
                package.version.to_string(),
                Some("update.restart"),
            ),
        };
        Some(UpdateCaption {
            label: i18n::format(key, &[("version", &version)]),
            action: command.map(|id| (id, version)),
        })
    }

    pub(super) fn take_ready(&mut self) -> Option<Prepared> {
        match std::mem::take(self) {
            Self::Ready(package) => Some(package),
            _ => None,
        }
    }

    fn complete(self) -> (Self, String) {
        let text = match &self {
            Self::Available(offer) => {
                i18n::format("updates.available", &[("version", &offer.version)])
            }
            Self::Ready(_) => i18n::text("updates.ready").into(),
            _ => i18n::text("updates.current").into(),
        };
        (self, text)
    }
}

impl Workspace {
    fn post_update_notice(
        &mut self,
        level: MessageLevel,
        message: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let level = match level {
            MessageLevel::Info => "info",
            MessageLevel::Warning => "warning",
            MessageLevel::Error => "error",
        };
        self.execute_command(
            "notification.show",
            json!({"message":message,"level":level}),
            Call::background(["notification.show"]),
            window,
            cx,
        );
    }

    fn activate_update(
        &mut self,
        request: &Invocation,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Execution<()> {
        match self.software_update {
            State::Checking | State::Downloading => {
                return Execution::failure(Failure::unavailable("update_busy"));
            }
            State::Ready(_) => {
                return self.close_for_command(CloseTarget::Update, request, window, cx);
            }
            _ => {}
        }
        let offer = match std::mem::take(&mut self.software_update) {
            State::Available(offer) => Some(offer),
            _ => None,
        };
        let (state, key) = if offer.is_some() {
            (State::Downloading, "updates.downloading")
        } else {
            (State::Checking, "updates.checking")
        };
        self.software_update = state;
        let (execution, done) = request.pending();
        self.post_update_notice(MessageLevel::Info, i18n::text(key).into(), window, cx);
        let worker = cx.background_executor().spawn(async move {
            if let Some(offer) = offer {
                return offer
                    .download()
                    .map(|package| State::Ready(package).complete());
            }
            software_update::check().map(|check| match check {
                Check::NoRelease => (State::Idle, i18n::text("updates.unpublished").into()),
                Check::Current => State::Idle.complete(),
                Check::Available(offer) => State::Available(offer).complete(),
            })
        });
        cx.spawn_in(window, async move |view, cx| {
            let result = worker.await;
            let _ = cx.update(|window, cx| {
                view.update(cx, |ws, cx| {
                    if done.is_cancelled() {
                        ws.software_update = State::Idle;
                        done.finish(Err(Failure::cancelled()));
                        cx.notify();
                        return;
                    }
                    let status = if result.is_ok() {
                        Ok(())
                    } else {
                        Err(Failure::failed("update_failed"))
                    };
                    let (state, level, text) = match result {
                        Ok((state, text)) => (state, MessageLevel::Info, text),
                        Err(error) => (
                            State::Idle,
                            MessageLevel::Error,
                            i18n::format("updates.failed", &[("error", &format!("{error:#}"))]),
                        ),
                    };
                    ws.software_update = state;
                    ws.post_update_notice(level, text, window, cx);
                    done.finish(status);
                    cx.notify();
                })
            });
        })
        .detach();
        execution
    }
}
