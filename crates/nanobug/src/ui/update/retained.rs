//! Retained ancestors must observe a changed epoch before deciding whether to reuse pixels.

use gpui::{AnyElement, EntityId, InteractiveElement, IntoElement, ParentElement, Styled, div};

/// Change only the paint cache scope. Entity identity, input state and prepared glyph rows survive.
pub(crate) fn retained_epoch(owner: EntityId, epoch: u64, content: AnyElement) -> AnyElement {
    div()
        .id(("ui-retained-owner", owner))
        .absolute()
        .left_0()
        .top_0()
        .size_full()
        .child(
            div()
                .id(("ui-retained-epoch", epoch))
                .absolute()
                .left_0()
                .top_0()
                .size_full()
                .child(content),
        )
        .into_any_element()
}
