use super::layout::in_corridor;
use crate::{
    grid::render::{Metrics, Panel, Rect},
    ui::{components::grid_view::GridView, text::TextSpacing},
};
use gpui::{App, Entity, Pixels, Point};
use nanobug::animation::scroll::ScrollInput;
use nanobug_ui_model::menu::{MenuEntry, MenuKind, MenuTree};
use std::{
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

static NEXT_INSTANCE: AtomicU64 = AtomicU64::new(1);

/// A one-shot hover token; replacement, movement and dismissal invalidate old timers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct HoverTicket {
    instance: u64,
    generation: u64,
    pub(crate) deadline: Instant,
}

impl HoverTicket {
    /// Platform timers may fire slightly early. Keep the same ticket and deadline.
    pub(crate) async fn wait(self, executor: &gpui::BackgroundExecutor) {
        while let Some(remaining) = self.deadline.checked_duration_since(Instant::now()) {
            executor
                .timer(remaining.max(Duration::from_millis(1)))
                .await;
        }
    }
}

/// Retained state for one visible menu level, separate from immutable declarations.
pub(super) struct Level {
    pub(super) key: String,
    pub(super) selected: Option<usize>,
    /// Disabled rows can explain their restriction without becoming keyboard action targets.
    pub(super) hovered: Option<usize>,
    pub(super) wheel: f32,
    pub(super) scroll: GridView,
    pub(super) panels: Option<[Entity<Panel>; 2]>,
}

/// Local menu interaction. Owners retain focus and execute returned opaque actions.
pub(crate) struct GridMenu {
    pub(super) tree: Arc<MenuTree>,
    pub(super) levels: Vec<Level>,
    pub(super) anchor: (usize, usize),
    pub(super) hint: String,
    pub(super) active: usize,
    pub(super) painted_areas: Vec<Rect>,
    wheel_target: usize,
    pending_wheel: Option<isize>,
    instance: u64,
    generation: u64,
    hover: Option<(usize, usize, HoverTicket)>,
    corridor_origin: Option<Point<Pixels>>,
    corridor_until: Option<Instant>,
}

impl Level {
    fn new(key: String, tree: &MenuTree) -> Self {
        Self {
            hovered: None,
            selected: tree.levels[&key]
                .items
                .iter()
                .position(MenuEntry::selectable),
            key,
            wheel: 0.,
            scroll: GridView::default(),
            panels: None,
        }
    }
}

impl GridMenu {
    /// Supply the currently active navigation labels before refreshing the layout.
    pub(crate) fn set_hint(&mut self, hint: String) {
        self.hint = hint;
    }

    /// Only geometry and selection contribute to hit freshness, never the menu's text payload.
    pub(crate) fn hit_signature(&self) -> Vec<(String, Option<usize>, u32)> {
        self.levels
            .iter()
            .map(|level| {
                (
                    level.key.clone(),
                    level.selected,
                    level.scroll.y().position().to_bits(),
                )
            })
            .collect()
    }

    /// Validate a bounded graph and open its root near the caret or pointer `anchor`.
    pub(crate) fn new(
        tree: MenuTree,
        anchor: (usize, usize),
        hint: String,
    ) -> Result<Self, String> {
        tree.validate()?;
        let root = Level::new(tree.root.clone(), &tree);
        Ok(Self {
            tree: Arc::new(tree),
            levels: vec![root],
            anchor,
            hint,
            active: 0,
            painted_areas: Vec::new(),
            wheel_target: 0,
            pending_wheel: None,
            instance: NEXT_INSTANCE.fetch_add(1, Ordering::Relaxed),
            generation: 0,
            hover: None,
            corridor_origin: None,
            corridor_until: None,
        })
    }

    pub(super) fn items(&self, depth: usize) -> &[MenuEntry] {
        &self.tree.levels[&self.levels[depth].key].items
    }

    /// Reconcile a publisher update by stable IDs without resetting local selection or scroll.
    pub(crate) fn update(&mut self, tree: MenuTree) -> Result<(), String> {
        if *self.tree == tree {
            return Ok(());
        }
        tree.validate()?;
        if self.tree.root != tree.root {
            self.levels = vec![Level::new(tree.root.clone(), &tree)];
        } else {
            for depth in 0..self.levels.len() {
                let key = &self.levels[depth].key;
                let Some(next) = tree.levels.get(key) else {
                    self.levels.truncate(depth);
                    break;
                };
                let selected = self.levels[depth]
                    .selected
                    .and_then(|row| self.items(depth).get(row))
                    .map(|entry| entry.id.as_str());
                let row = next
                    .items
                    .iter()
                    .position(|entry| entry.selectable() && Some(entry.id.as_str()) == selected)
                    .or_else(|| next.items.iter().position(MenuEntry::selectable));
                self.levels[depth].selected = row;
                if let Some(child) = self.levels.get(depth + 1)
                    && !row.is_some_and(|row| matches!(&next.items[row].kind, MenuKind::Submenu { menu } if *menu == child.key)) {
                    self.levels.truncate(depth + 1);
                    break;
                }
            }
        }
        self.tree = Arc::new(tree);
        self.active = self.active.min(self.levels.len() - 1);
        self.wheel_target = self.wheel_target.min(self.levels.len() - 1);
        self.cancel_hover();
        Ok(())
    }

    /// Recompute the shortcut column by stable item ID, preserving every menu level
    /// and selection. A caller must refresh the geometry before the next hit test.
    pub(crate) fn update_shortcuts(&mut self, mut shortcut: impl FnMut(&str) -> Option<String>) {
        let mut changed = false;
        for level in Arc::make_mut(&mut self.tree).levels.values_mut() {
            for item in &mut level.items {
                let next = shortcut(&item.id);
                if item.shortcut != next {
                    item.shortcut = next;
                    changed = true;
                }
            }
        }
        // Republishing bindings for another context must not strand a stationary pointer.
        if changed {
            self.cancel_hover();
        }
    }

    /// Re-anchor an explicit selection when layout changes; pointer anchors stay fixed.
    pub(crate) fn set_anchor(&mut self, anchor: (usize, usize)) {
        self.anchor = anchor;
    }

    /// Root-only accelerators must not trigger while a child owns keyboard navigation.
    pub(crate) fn root_active(&self) -> bool {
        self.active == 0
    }

    /// Rebind only the level that currently owns keyboard input.
    pub(crate) fn active_level(&self) -> &str {
        &self.levels[self.active].key
    }

    /// Validate a retained action against the current level, never against a hidden parent.
    pub(crate) fn select_entry(&mut self, id: &str) -> bool {
        let Some(row) = self
            .items(self.active)
            .iter()
            .position(|item| item.id == id && item.selectable())
        else {
            return false;
        };
        self.select(self.active, row);
        true
    }

    /// Current action or submenu in the menu level owning keyboard navigation.
    pub(crate) fn selected(&self) -> Option<&MenuEntry> {
        self.levels[self.active]
            .selected
            .and_then(|row| self.items(self.active).get(row))
    }

    /// Move among selectable rows without wrapping or changing the underlying editor.
    pub(crate) fn move_selection(&mut self, delta: isize) {
        for level in &mut self.levels {
            level.hovered = None;
        }
        let candidates: Vec<_> = self
            .items(self.active)
            .iter()
            .enumerate()
            .filter_map(|(row, entry)| entry.selectable().then_some(row))
            .collect();
        if candidates.is_empty() {
            return;
        }
        let current = self.levels[self.active]
            .selected
            .and_then(|row| candidates.binary_search(&row).ok())
            .unwrap_or(0);
        let next = current
            .saturating_add_signed(delta)
            .min(candidates.len() - 1);
        self.levels[self.active].selected = Some(candidates[next]);
        self.levels.truncate(self.active + 1);
        self.cancel_hover();
    }

    /// Open only a submenu. A right arrow on a leaf is intentionally a no-op.
    pub(crate) fn open_submenu(&mut self) -> bool {
        let Some(MenuEntry {
            kind: MenuKind::Submenu { menu },
            ..
        }) = self.selected()
        else {
            return false;
        };
        let key = menu.clone();
        let child = self.active + 1;
        if !self.levels.get(child).is_some_and(|level| level.key == key) {
            self.levels.truncate(child);
            self.levels.push(Level::new(key, &self.tree));
        }
        self.active = child;
        self.cancel_hover();
        true
    }

    /// Close one submenu. False means Esc can dismiss the root; Left remains consumed.
    pub(crate) fn back(&mut self) -> bool {
        if self.active == 0 {
            if self.levels.len() == 1 {
                return false;
            }
            self.levels.truncate(1);
        } else {
            self.levels.truncate(self.active);
            self.active -= 1;
        }
        self.cancel_hover();
        true
    }

    /// Resolve a unique enabled mnemonic on the active level, without moving its cursor.
    fn mnemonic_row(&self, letter: char) -> Option<usize> {
        let mut matches = self
            .items(self.active)
            .iter()
            .enumerate()
            .filter_map(|(row, entry)| {
                (entry.selectable()
                    && entry
                        .mnemonic
                        .is_some_and(|ch| ch.eq_ignore_ascii_case(&letter)))
                .then_some(row)
            });
        let first = matches.next()?;
        matches.next().is_none().then_some(first)
    }

    pub(crate) fn has_mnemonic(&self, letter: char) -> bool {
        self.mnemonic_row(letter).is_some()
    }

    pub(crate) fn select_mnemonic(&mut self, letter: char) -> bool {
        if let Some(row) = self.mnemonic_row(letter) {
            self.levels[self.active].selected = Some(row);
            self.levels.truncate(self.active + 1);
            self.cancel_hover();
            true
        } else {
            false
        }
    }

    /// Whether any visible level contains the pointer, including its border/disabled rows.
    pub(crate) fn contains(
        &self,
        point: Point<Pixels>,
        viewport: Rect,
        spacing: &TextSpacing,
        metrics: Metrics,
    ) -> bool {
        self.areas(viewport, spacing)
            .iter()
            .any(|area| area.pixels(metrics).contains(&point))
    }

    fn hit(
        &self,
        point: Point<Pixels>,
        viewport: Rect,
        spacing: &TextSpacing,
        metrics: Metrics,
    ) -> Option<(usize, usize)> {
        self.areas(viewport, spacing)
            .iter()
            .enumerate()
            .rev()
            .find_map(|(depth, area)| {
                let body = self.body(depth, *area).pixels(metrics);
                if !body.contains(&point) {
                    return None;
                }
                let scroll = self.levels[depth].scroll.y();
                let row = scroll.first_cell()
                    + (f32::from(point.y - body.origin.y) / metrics.lh + scroll.fraction()).floor()
                        as usize;
                self.items(depth)
                    .get(row)
                    .filter(|entry| !matches!(entry.kind, MenuKind::Separator))
                    .map(|_| (depth, row))
            })
    }

    /// Select a clicked row using the same clipped, animated geometry as painting.
    pub(crate) fn select_point(
        &mut self,
        point: Point<Pixels>,
        viewport: Rect,
        spacing: &TextSpacing,
        metrics: Metrics,
    ) -> bool {
        self.cancel_hover();
        let Some((depth, row)) = self.hit(point, viewport, spacing, metrics) else {
            return false;
        };
        if !self.items(depth)[row].selectable() {
            return false;
        }
        self.select(depth, row);
        true
    }

    fn select(&mut self, depth: usize, row: usize) {
        self.active = depth;
        if self.levels[depth].selected != Some(row) {
            self.levels.truncate(depth + 1);
            self.levels[depth].selected = Some(row);
        }
    }

    /// Update local hover and return a new one-shot timer only when its target changes.
    pub(crate) fn hover(
        &mut self,
        point: Point<Pixels>,
        viewport: Rect,
        spacing: &TextSpacing,
        metrics: Metrics,
        now: Instant,
    ) -> Option<HoverTicket> {
        let areas = self.areas(viewport, spacing);
        if let Some(origin) = self.corridor_origin {
            let toward_child = areas
                .iter()
                .skip(1)
                .any(|area| in_corridor(origin, point, area.pixels(metrics)));
            if toward_child {
                let until = *self
                    .corridor_until
                    .get_or_insert(now + Duration::from_millis(300));
                if now < until {
                    return None;
                }
            }
        }
        self.corridor_until = None;
        let Some((depth, row)) = self.hit(point, viewport, spacing, metrics) else {
            for level in &mut self.levels {
                level.hovered = None;
            }
            self.cancel_hover();
            return None;
        };
        for level in &mut self.levels {
            level.hovered = None;
        }
        self.levels[depth].hovered = Some(row);
        if !self.items(depth)[row].selectable() {
            self.cancel_hover();
            return None;
        }
        self.corridor_origin = Some(point);
        let unchanged = self.levels[depth].selected == Some(row);
        self.select(depth, row);
        if !matches!(self.items(depth)[row].kind, MenuKind::Submenu { .. })
            || unchanged && self.levels.len() > depth + 1
        {
            self.cancel_hover();
            return None;
        }
        if self.hover.is_some_and(|(d, r, _)| d == depth && r == row) {
            return None;
        }
        self.cancel_hover();
        let ticket = HoverTicket {
            instance: self.instance,
            generation: self.generation,
            deadline: now + Duration::from_millis(200),
        };
        self.hover = Some((depth, row, ticket));
        Some(ticket)
    }

    /// Complete a still-current hover timer without executing a leaf action.
    pub(crate) fn finish_hover(&mut self, ticket: HoverTicket, now: Instant) -> bool {
        let Some((depth, row, pending)) = self.hover else {
            return false;
        };
        if pending != ticket || now < ticket.deadline || self.levels[depth].selected != Some(row) {
            return false;
        }
        self.active = depth;
        self.open_submenu()
    }

    fn cancel_hover(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        self.hover = None;
        self.pending_wheel = None;
    }

    /// The hit belongs to this menu only for the synchronous navigation command.
    pub(crate) fn pending_wheel(&self) -> Option<isize> {
        self.pending_wheel
    }

    pub(crate) fn finish_wheel(&mut self) {
        self.pending_wheel = None;
    }

    /// Identity within this menu while the owner advances a retained scroll frame.
    pub(crate) fn navigation_target(&self) -> (usize, Option<usize>) {
        (self.active, self.levels[self.active].selected)
    }

    /// Accumulate wheel fractions for the pointed menu level; never scroll an underlying view.
    pub(crate) fn wheel_rows(
        &mut self,
        point: Point<Pixels>,
        rows: f32,
        viewport: Rect,
        spacing: &TextSpacing,
        metrics: Metrics,
    ) -> Option<isize> {
        self.pending_wheel = None;
        let areas = self.areas(viewport, spacing);
        let depth = areas
            .iter()
            .rposition(|area| area.pixels(metrics).contains(&point))?;
        self.cancel_hover();
        let height = self.body(depth, areas[depth]).h;
        if height == 0 || self.items(depth).len() <= height {
            return None;
        }
        let level = &mut self.levels[depth];
        level.wheel += rows;
        let whole = level.wheel.trunc() as isize;
        level.wheel -= whole as f32;
        if whole == 0 {
            return None;
        }
        self.wheel_target = depth;
        self.pending_wheel = Some(whole);
        self.pending_wheel
    }

    /// Advance all visible smooth-scroll models through the workspace frame scheduler.
    pub(crate) fn advance(
        &mut self,
        input: ScrollInput,
        viewport: Rect,
        spacing: &TextSpacing,
        now: f64,
    ) {
        let areas = self.areas(viewport, spacing);
        for (depth, area) in areas.into_iter().enumerate() {
            let height = self.body(depth, area).h;
            let len = self.items(depth).len();
            let local = match input {
                ScrollInput::Wheel(_) if depth != self.wheel_target => ScrollInput::Advance,
                ScrollInput::Reveal if depth != self.active => ScrollInput::Advance,
                input => input,
            };
            let level = &mut self.levels[depth];
            let (row, _) = level
                .scroll
                .y_mut()
                .track_rows(local, level.selected, height, len, now);
            if row != level.selected {
                let first = level.scroll.y().first_cell();
                let last = (first + height).min(len);
                let selected = (first..last)
                    .filter(|row| self.items(depth)[*row].selectable())
                    .min_by_key(|candidate| candidate.abs_diff(row.unwrap_or(first)));
                if let Some(selected) = selected {
                    self.levels[depth].selected = Some(selected);
                    self.levels.truncate(depth + 1);
                    self.active = self.active.min(depth);
                    break;
                }
            }
        }
    }

    pub(crate) fn scrolling(&self) -> bool {
        self.levels.iter().any(|level| level.scroll.is_active())
    }

    /// Update retained layers after font, DPI or theme changes.
    pub(crate) fn set_appearance(&self, metrics: Metrics, cx: &mut App) {
        for level in &self.levels {
            for panel in level.panels.iter().flatten() {
                panel.update(cx, |panel, cx| panel.set_appearance(metrics, cx));
            }
        }
    }
}
