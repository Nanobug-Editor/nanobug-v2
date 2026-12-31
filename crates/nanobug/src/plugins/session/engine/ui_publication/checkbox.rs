//! Retain a focused checkbox action only across a verified unrelated paint.
//! Keep weak references. Neither abandoned frames nor authority from another opening can be revived.
use super::*;
use crate::plugins::session::{DisplayedCheckbox, Surface, checkbox_cursor_callback};
use serde_json::{Value, json};
use std::sync::Weak;

#[derive(Default)]
pub(super) struct Paints {
    current: Option<Frame>,
    previous: Option<Frame>,
    guards: Vec<ViewGuard>,
}

pub(in crate::plugins::session::engine) struct Frame {
    frame: Weak<GridSurface>,
    publication: Weak<PublishedFrame>,
    cursor: Option<Cursor>,
}

/// Last host-reported cursor for this exact painted list, never a guest-supplied target.
pub(super) struct Cursor {
    pane: String,
    row: String,
}

impl Paints {
    pub(super) fn invalidate(&mut self) {
        self.previous = None;
        self.current = None;
    }

    pub(super) fn accept(&mut self, surface: &Surface, guards: Vec<ViewGuard>) {
        self.previous = self.current.take().filter(|_| self.guards == guards);
        self.guards = guards;
        self.current = surface
            .publication
            .as_ref()
            .filter(|_| surface.frame.panel.is_some())
            .map(|lease| Frame {
                frame: Arc::downgrade(&surface.frame),
                publication: Arc::downgrade(lease),
                cursor: None,
            });
    }
}

fn native_instance(lease: &PublishedFrame, channel: &Channel) -> Option<(SurfaceHandle, u64)> {
    channel.grant.surfaces.iter().find_map(|handle| {
        let scene = lease.snapshot().surface(channel.owner, *handle)?;
        let content = scene.root.resources.get(&ResourceSlot::Content)?;
        (!scene.hidden && content.kind == ResourceKind::NativePanel)
            .then(|| scene.instance(&scene.root.id).map(|id| (*handle, id)))?
    })
}

impl Engine {
    /// Only the validated native on_select route can acknowledge a local cursor.
    /// Reject an intervening write, changed document, or different list version.
    pub(in crate::plugins::session::engine) fn checkbox_cursor(
        &self,
        key: &Key,
        revision: u64,
        pane: &str,
        action: &str,
        argument: &Value,
    ) -> Option<Frame> {
        let surface = self
            .view
            .surfaces
            .get(key)
            .filter(|s| s.revision == revision)?;
        let panel = surface.frame.panel.as_ref()?;
        let entry = panel.panes.iter().find(|p| p.id == pane)?;
        if !checkbox_cursor_callback(entry, action)
            || panel.selection_groups.contains_key(pane)
            || !panel.validated_navigation(pane, action, argument)
        {
            return None;
        }
        let row = argument.get("id")?.as_str()?;
        let channel = self.ui_publications.get(key)?;
        let source = channel.checks.current.as_ref()?;
        (source.frame.ptr_eq(&Arc::downgrade(&surface.frame))
            && self.ui_guards(key) == channel.checks.guards
            && *argument
                == callback(
                    pane,
                    row,
                    panel.focus_revision,
                    panel.list_snapshots.get(pane)?.revision,
                ))
        .then(|| Frame {
            frame: source.frame.clone(),
            publication: source.publication.clone(),
            cursor: Some(Cursor {
                pane: pane.to_owned(),
                row: row.to_owned(),
            }),
        })
    }

    /// The native selection request is now queued. Only its own request token
    /// advanced since checkbox_cursor inspected this same supervisor turn.
    pub(in crate::plugins::session::engine) fn sent_checkbox_cursor(
        &mut self,
        key: &Key,
        frame: Frame,
    ) {
        let guards = self.ui_guards(key);
        if let Some(channel) = self.ui_publications.get_mut(key) {
            channel.checks.current = Some(frame);
            channel.checks.guards = guards;
        }
    }

    /// The caller checks the active key, generation and panel identity against the live worker.
    /// The first request consumes the opportunity, even before its guest response is available.
    pub(in crate::plugins::session::engine) fn displayed_checkbox(
        &self,
        key: &Key,
        surface: &Surface,
        checked: &DisplayedCheckbox,
        pane: &str,
        action: &str,
        argument: &Value,
    ) -> bool {
        let revision = checked.publication.snapshot().epoch;
        if revision.checked_add(1) != Some(surface.revision) {
            return false;
        }
        let Some(channel) = self
            .ui_publications
            .get(key)
            .filter(|entry| entry.generation == surface.generation)
        else {
            return false;
        };
        let paints = &channel.checks;
        let (Some(previous), Some(current), Some(now), Some(next)) = (
            &paints.previous,
            &paints.current,
            &surface.publication,
            &surface.frame.panel,
        ) else {
            return false;
        };
        let old = &checked.publication;
        let Some(before) = checked.frame.panel.as_ref() else {
            return false;
        };
        old.is_presented()
            && previous.frame.ptr_eq(&Arc::downgrade(&checked.frame))
            && previous.publication.ptr_eq(&Arc::downgrade(old))
            && before.revision == revision
            && now.snapshot().epoch == surface.revision
            && next.revision == surface.revision
            && current.frame.ptr_eq(&Arc::downgrade(&surface.frame))
            && current.publication.ptr_eq(&Arc::downgrade(now))
            && native_instance(old, channel)
                .is_some_and(|id| native_instance(now, channel) == Some(id))
            && self.ui_guards(key) == paints.guards
            && same_checkbox(
                before,
                next,
                pane,
                action,
                argument,
                previous.cursor.as_ref(),
            )
    }
}

fn callback(pane: &str, id: &str, focus: u64, rows: u64) -> Value {
    json!({"pane":pane,"focus":pane,"focus_revision":focus,
        "rows_revision":rows,"selected":id,"id":id})
}

pub(super) fn same_checkbox(
    old: &panel::Panel,
    new: &panel::Panel,
    pane: &str,
    action: &str,
    argument: &Value,
    cursor: Option<&Cursor>,
) -> bool {
    let clear = |p: &panel::Panel| {
        !p.closed
            && p.menu.is_none()
            && p.context_menu.is_none()
            && p.open_file.is_none()
            && p.locked_panes.is_empty()
            && p.action_locks.is_empty()
    };
    // The input owner supplies the real focus and selected row. An unrelated refresh
    // may acknowledge that exact local focus, but must not send us to a new control.
    let confirmed = new.focus.as_deref() == Some(pane)
        && old.focus != new.focus
        && old.focus_revision < new.focus_revision;
    let same_focus = old.focus == new.focus && old.focus_revision == new.focus_revision;
    if !clear(old)
        || !clear(new)
        || old.id != new.id
        || old.layout != new.layout
        || !(same_focus || confirmed)
        || old.activity_command != new.activity_command
        || old.metadata_actions != new.metadata_actions
        || old.selection_groups != new.selection_groups
        || old.selection_groups.contains_key(pane)
        || old.row_overlays.get(pane) != new.row_overlays.get(pane)
    {
        return false;
    }
    let Some(snapshot) = new
        .list_snapshots
        .get(pane)
        .filter(|snapshot| old.list_snapshots.get(pane) == Some(snapshot))
    else {
        return false;
    };
    let Some(entry) = new.panes.iter().find(|entry| entry.id == pane) else {
        return false;
    };
    // Compare the entire row baseline (shared pages are a pointer comparison), projection,
    // selection and declarations. A key alias must have the same empty callback arguments.
    let Some(before) = old.panes.iter().find(|p| p.id == pane) else {
        return false;
    };
    let mut observed;
    let displayed = if let Some(cursor) = cursor {
        if cursor.pane != pane || argument["id"].as_str() != Some(&cursor.row) {
            return false;
        }
        observed = before.clone();
        let panel::Content::List { selected, .. } = &mut observed.content else {
            return false;
        };
        *selected = Some(cursor.row.clone());
        &observed
    } else {
        before
    };
    if displayed != entry
        || !entry
            .bindings
            .iter()
            .any(|b| b.key == "Checkbox" && b.action == action)
        || entry
            .bindings
            .iter()
            .any(|b| b.action == action && !b.argument.is_null())
    {
        return false;
    }
    let panel::Content::List {
        rows,
        selected: Some(id),
        ..
    } = &entry.content
    else {
        return false;
    };
    rows.iter()
        .any(|row| &row.id == id && !row.disabled && row.checkbox.is_some())
        && *argument == callback(pane, id, old.focus_revision, snapshot.revision)
}
