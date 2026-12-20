//! Project one text pane or a complete comparison group without changing its published layout.

use super::*;

impl NativePanel {
    /// Resolve the focused text window, including every column sharing its comparison scroll group.
    /// An interior action footer belongs to its text window for fullscreen selection.
    pub(in crate::grid) fn fullscreen_target(&self) -> Option<Vec<String>> {
        let owner = self
            .footers
            .iter()
            .find_map(|(owner, footer)| (footer == &self.focus).then_some(owner.as_str()))
            .unwrap_or(&self.focus);
        let pane = self.frame.panes.iter().find(|pane| pane.id == owner)?;
        let Content::Text { document } = &pane.content else {
            return None;
        };
        Some(
            self.frame
                .panes
                .iter()
                .filter_map(|pane| {
                    let Content::Text {
                        document: candidate,
                    } = &pane.content
                    else {
                        return None;
                    };
                    (pane.id == owner
                        || document
                            .presentation
                            .scroll_group
                            .as_ref()
                            .is_some_and(|group| {
                                candidate.presentation.scroll_group.as_ref() == Some(group)
                            }))
                    .then(|| pane.id.clone())
                })
                .collect(),
        )
    }

    /// Apply the workspace's temporary `panes` selection; `None` restores the published layout.
    pub(in crate::grid) fn set_fullscreen_panes(&mut self, panes: Option<Vec<String>>) {
        self.fullscreen_panes = panes;
    }

    /// Keep selected text windows and their interior controls while removing unrelated ancestors.
    pub(super) fn fullscreen_layout(&self) -> Option<Layout> {
        project_layout(&self.frame.layout, self.fullscreen_panes.as_ref()?)
    }
}

/// Prune `layout` to `panes`, retaining comparison axes, weights and action footers.
fn project_layout(layout: &Layout, panes: &[String]) -> Option<Layout> {
    match layout {
        Layout::Pane { id } | Layout::PaneWithFooter { id, .. } => {
            panes.contains(id).then(|| layout.clone())
        }
        Layout::Inline { .. } => None,
        Layout::Frame { child, .. } | Layout::ExpandedRow { child, .. } => {
            project_layout(child, panes)
        }
        Layout::Split { axis, children } => {
            let mut children: Vec<_> = children
                .iter()
                .filter_map(|child| {
                    Some(nanobug_plugin_sdk::panel::LayoutItem {
                        size: child.size,
                        node: project_layout(&child.node, panes)?,
                    })
                })
                .collect();
            match children.len() {
                0 => None,
                1 => Some(children.pop()?.node),
                _ => Some(Layout::Split {
                    axis: *axis,
                    children,
                }),
            }
        }
    }
}

#[cfg(test)]
mod tests;
