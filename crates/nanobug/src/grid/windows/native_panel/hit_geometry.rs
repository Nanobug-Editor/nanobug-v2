//! Exact native input geometry, including sub-cell animation that does not rebuild text layers.
use super::*;

#[derive(Clone, PartialEq)]
pub(in crate::grid) struct HitGeometry {
    panes: Vec<(String, Rect, u64, u64)>,
    menu: (bool, u64, usize),
    context: Vec<(String, Option<usize>, u32)>,
}

impl NativePanel {
    pub(in crate::grid) fn hit_geometry(&self) -> HitGeometry {
        HitGeometry {
            context: self
                .context_menu
                .as_ref()
                .filter(|_| self.context_open())
                .map_or_else(Vec::new, |menu| menu.hit_signature()),
            panes: self
                .areas
                .iter()
                .filter_map(|(id, area)| {
                    let state = self.panes.get(id)?;
                    let scroll = state
                        .editor
                        .as_ref()
                        .map(|editor| &editor.buffer().scroll)
                        .unwrap_or(&state.scroll);
                    Some((
                        id.clone(),
                        *area,
                        u64::from(scroll.x().position().to_bits()),
                        u64::from(scroll.y().position().to_bits()),
                    ))
                })
                .collect(),
            menu: (
                self.menu_open(),
                u64::from(self.menu_scroll.y().position().to_bits()),
                self.menu_selected,
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn subcell_scroll_changes_hit_geometry_without_changing_first_row() {
        let frame: Panel = serde_json::from_value(serde_json::json!({
            "id":"scroll", "layout":{"type":"pane","id":"list"},
            "panes":[{"id":"list","title":"Rows","content":{"type":"list","rows":[]}}]
        }))
        .unwrap();
        let mut panel = NativePanel::new(&frame, 1, "");
        panel.layout(Rect {
            x: 0,
            y: 0,
            w: 40,
            h: 20,
        });
        panel
            .panes
            .get_mut("list")
            .unwrap()
            .scroll
            .y_mut()
            .request(1, 100, 0.);
        panel
            .panes
            .get_mut("list")
            .unwrap()
            .scroll
            .y_mut()
            .advance(0.015);
        let first = panel.panes["list"].scroll.y().first_cell();
        let before = panel.hit_geometry();
        panel
            .panes
            .get_mut("list")
            .unwrap()
            .scroll
            .y_mut()
            .advance(0.025);
        assert_eq!(first, panel.panes["list"].scroll.y().first_cell());
        assert!(
            before != panel.hit_geometry(),
            "same-row translation must invalidate old pixel hit testing"
        );
    }
}
