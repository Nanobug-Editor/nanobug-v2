//! Native macro behavior through actual workspace commands and input events.
mod history;
mod interrupt;
mod protected_ex;
mod recording;
mod sequence;
mod waiting;
use super::super::defaults;
use super::{
    Binding, Call, Context, Keymap, Layer, Result, Source, Window, Workspace, ensure, json, key,
    run_key_test,
};
use super::{Focus, run_config_test, text};
use gpui::{ClipboardItem, EntityInputHandler};
use nanobug::vim::Mode;
use std::time::{Duration, Instant};

pub(super) fn keys(
    ws: &mut Workspace,
    window: &mut Window,
    cx: &mut Context<Workspace>,
    values: &'static str,
) -> Result<()> {
    for value in values.split_ascii_whitespace() {
        key(ws, value, false, window, cx)?;
    }
    Ok(())
}
