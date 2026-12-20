//! One explicit action per step. A download cannot close the workspace on its own.
use super::{CloseTarget, Workspace};
use crate::{
    grid::render::MessageLevel,
    software_update::{self, Check, Offer, Prepared},
};
use gpui::{Context, Window};
use nanobug::i18n;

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
    pub(super) fn caption(&self) -> Option<(String, bool)> {
        if !cfg!(all(windows, target_arch = "x86_64")) {
            return None;
        }
        let (key, version, enabled) = match self {
            Self::Idle => ("updates.check", env!("CARGO_PKG_VERSION").to_owned(), true),
            Self::Checking => ("updates.checking", String::new(), false),
            Self::Available(offer) => ("updates.download", offer.version.to_string(), true),
            Self::Downloading => ("updates.downloading", String::new(), false),
            Self::Ready(package) => ("updates.restart", package.version.to_string(), true),
        };
        Some((i18n::format(key, &[("version", &version)]), enabled))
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
    pub(super) fn activate_update(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.software_update {
            State::Checking | State::Downloading => return,
            State::Ready(_) => {
                self.request_close(CloseTarget::Update, window, cx);
                return;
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
        self.show_notice(MessageLevel::Info, i18n::text(key).into(), window, cx);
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
                    let (state, level, text) = match result {
                        Ok((state, text)) => (state, MessageLevel::Info, text),
                        Err(error) => (
                            State::Idle,
                            MessageLevel::Error,
                            i18n::format("updates.failed", &[("error", &format!("{error:#}"))]),
                        ),
                    };
                    ws.software_update = state;
                    ws.show_notice(level, text, window, cx);
                    cx.notify();
                })
            });
        })
        .detach();
    }
}
