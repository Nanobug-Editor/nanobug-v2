//! Minimal view-aware surface for exercising the real preview transport.
#![cfg(target_arch = "wasm32")]

use nanobug_plugin_sdk::{
    Input, Output,
    preview::{Drawing, Frame, Texture, Update},
    view::{ViewCapability, ViewContext, ViewGrant},
};

nanobug_plugin_sdk::export_plugin!(run);
nanobug_plugin_sdk::export_preview!(render, with_view);

fn run(_: Input) -> Output {
    Output::default()
}

fn render(
    update: Update,
    source: Option<&[u8]>,
    view: Option<ViewGrant>,
) -> Result<Drawing, String> {
    let view = view.ok_or("missing host grant")?;
    if view.context != ViewContext::Diff
        || view.capabilities != [ViewCapability::CompareText].into()
        || !update.embedded
    {
        return Err("unexpected view contract".into());
    }
    let texture = Texture {
        id: 1,
        size: [1, 1],
        layers: 1,
    };
    let pixels = if update.retained == Some(texture) {
        Vec::new()
    } else {
        vec![vec![64, 100, 120, 255].into()]
    };
    Ok(Drawing {
        frame: Frame {
            texture,
            layer: 0,
            rect: [0., 0., update.viewport[0], update.viewport[1]],
            next_frame: false,
            hint: "diff".into(),
            state: source.map_or(update.state, |bytes| bytes.len().to_string()),
        },
        pixels,
    })
}
