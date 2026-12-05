//! Apply structural operations only to an unpublished candidate.

use crate::{NodeSpec, UiOp};
use std::collections::BTreeSet;

pub(crate) fn find<'a>(root: &'a NodeSpec, id: &str) -> Option<&'a NodeSpec> {
    if root.id == id {
        Some(root)
    } else {
        root.children.iter().find_map(|child| find(child, id))
    }
}

pub(crate) fn find_mut<'a>(root: &'a mut NodeSpec, id: &str) -> Option<&'a mut NodeSpec> {
    if root.id == id {
        Some(root)
    } else {
        root.children
            .iter_mut()
            .find_map(|child| find_mut(child, id))
    }
}

fn take(root: &mut NodeSpec, id: &str) -> Option<NodeSpec> {
    if let Some(index) = root.children.iter().position(|child| child.id == id) {
        return Some(root.children.remove(index));
    }
    root.children.iter_mut().find_map(|child| take(child, id))
}

fn insert(
    root: &mut NodeSpec,
    parent: &str,
    before: &Option<String>,
    node: NodeSpec,
) -> Result<(), &'static str> {
    let parent = find_mut(root, parent).ok_or("unknown parent")?;
    if !parent.kind.accepts_children() {
        return Err("parent cannot own children");
    }
    let index = match before {
        Some(id) => parent
            .children
            .iter()
            .position(|child| child.id == *id)
            .ok_or("before is not a child of parent")?,
        None => parent.children.len(),
    };
    parent.children.insert(index, node);
    Ok(())
}

fn retire(node: &NodeSpec, retired: &mut BTreeSet<String>) {
    retired.insert(node.id.clone());
    for child in &node.children {
        retire(child, retired);
    }
}

pub(crate) fn apply(
    root: &mut NodeSpec,
    op: &UiOp,
    retired: &mut BTreeSet<String>,
) -> Result<(), &'static str> {
    match op {
        UiOp::Insert {
            parent,
            before,
            node,
        } => insert(root, parent, before, node.clone()),
        UiOp::Remove { node } => {
            let old = take(root, node).ok_or("cannot remove root or unknown node")?;
            retire(&old, retired);
            Ok(())
        }
        UiOp::Move {
            node,
            parent,
            before,
        } => {
            let target = find(root, node).ok_or("unknown move target")?;
            if find(target, parent).is_some() {
                return Err("move would form a cycle");
            }
            if before.as_deref() == Some(node.as_str()) {
                return Err("cannot move a node before itself");
            }
            let target = take(root, node).ok_or("cannot move root")?;
            insert(root, parent, before, target)
        }
        UiOp::Replace { node, replacement } => {
            let target = find_mut(root, node).ok_or("unknown replacement target")?;
            retire(target, retired);
            *target = replacement.clone();
            Ok(())
        }
        _ => Err("not a structural operation"),
    }
}
