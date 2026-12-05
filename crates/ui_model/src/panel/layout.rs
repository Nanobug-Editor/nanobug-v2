//! Bounded layout checks shared by raw packet validation and the prepared UI adapter.

use super::{BTreeSet, Content, Layout, Pane, Panel, Size, expanded};

pub(super) fn validate(panel: &Panel) -> Result<usize, String> {
    validate_inner(panel, false)
}

pub(super) fn validate_template(panel: &Panel) -> Result<usize, String> {
    validate_inner(panel, true)
}

fn validate_inner(panel: &Panel, template: bool) -> Result<usize, String> {
    if panel.id.is_empty()
        || panel.id.len() > 256
        || panel.panes.is_empty()
        || panel.panes.len() > 64
    {
        return Err("Native panel needs a bounded identity and 1–64 panes".into());
    }
    let mut ids = BTreeSet::new();
    for pane in &panel.panes {
        if pane.id.is_empty() || !ids.insert(pane.id.as_str()) {
            return Err("Native panel pane identities must be unique".into());
        }
    }
    let mut bytes = 0;
    let retained: BTreeSet<_> = panel
        .list_snapshots
        .iter()
        .filter_map(|(id, snapshot)| (template && snapshot.retain_rows).then_some(id.as_str()))
        .collect();
    walk(
        &panel.layout,
        0,
        &ids,
        &mut BTreeSet::new(),
        &panel.panes,
        &retained,
        &mut bytes,
    )?;
    Ok(bytes)
}

fn walk<'a>(
    node: &'a Layout,
    depth: usize,
    ids: &BTreeSet<&str>,
    leaves: &mut BTreeSet<&'a str>,
    panes: &[Pane],
    retained: &BTreeSet<&str>,
    bytes: &mut usize,
) -> Result<(), String> {
    if depth > 16 {
        return Err("Native layout nesting exceeds 16".into());
    }
    match node {
        Layout::PaneWithFooter { id, footer, rows } => {
            if !(1..=8).contains(rows)
                || !panes
                    .iter()
                    .any(|pane| pane.id == *id && matches!(pane.content, Content::Text { .. }))
                || !panes.iter().any(|pane| {
                    pane.id == *footer && matches!(pane.content, Content::Buttons { .. })
                })
            {
                return Err(
                    "Native window footers require a text pane, buttons and 1–8 rows".into(),
                );
            }
            for pane in [id, footer] {
                if !ids.contains(pane.as_str()) || !leaves.insert(pane.as_str()) {
                    return Err("Native layout has an unknown or repeated pane".into());
                }
            }
        }
        Layout::Pane { id } | Layout::Inline { id } => {
            if !ids.contains(id.as_str()) || !leaves.insert(id.as_str()) {
                return Err("Native layout has an unknown or repeated pane".into());
            }
            if matches!(node, Layout::Inline { .. })
                && panes
                    .iter()
                    .any(|pane| pane.id == *id && matches!(pane.content, Content::Text { .. }))
            {
                return Err("Native text editors require their ordinary pane frame".into());
            }
        }
        Layout::Frame { title, child } => {
            *bytes += title.len();
            walk(child, depth + 1, ids, leaves, panes, retained, bytes)?;
        }
        Layout::ExpandedRow { row, next, child } => {
            if std::iter::once(row.as_str())
                .chain(next.as_deref())
                .any(|id| retained.contains(id))
            {
                for id in std::iter::once(row.as_str()).chain(next.as_deref()) {
                    if !panes
                        .iter()
                        .any(|pane| pane.id == id && matches!(pane.content, Content::List { .. }))
                    {
                        return Err("Expanded row boundaries require list panes".into());
                    }
                }
            } else {
                expanded::validate(row, next.as_deref(), panes)?;
            }
            for id in std::iter::once(row.as_str()).chain(next.as_deref()) {
                if !ids.contains(id) || !leaves.insert(id) {
                    return Err("Native layout has an unknown or repeated pane".into());
                }
            }
            walk(child, depth + 1, ids, leaves, panes, retained, bytes)?;
        }
        Layout::Split { children, .. } => {
            if children.is_empty() || children.len() > 64 {
                return Err("Native split needs 1–64 children".into());
            }
            for child in children {
                if matches!(child.size, Size::Fixed(0) | Size::Flex(0)) {
                    return Err("Native split size must be positive".into());
                }
                walk(&child.node, depth + 1, ids, leaves, panes, retained, bytes)?;
            }
        }
    }
    Ok(())
}
