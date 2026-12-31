//! Cross-window regressions covering pane geometry, filesystem transfers and editor-owned buffers.

use super::{
    editor::EditorWindow,
    manager::{ManagerWindow, Transfer},
};
use crate::grid::render::Rect;
use nanobug::document::Document;
use std::{fs, path::Path};

/// Both windows start scrolling directly inside the border; the manager includes its root node.
#[test]
fn editor_and_manager_keep_their_first_scrollable_row() {
    let area = Rect {
        x: 5,
        y: 7,
        w: 18,
        h: 8,
    };
    let editor_body = Rect {
        x: 6,
        y: 8,
        w: 16,
        h: 6,
    };
    assert_eq!(EditorWindow::body(area), editor_body);
    assert_eq!(ManagerWindow::body(area), editor_body);

    let short = Rect { h: 3, ..area };
    assert_eq!(EditorWindow::body(short).h, 1);
    assert_eq!(ManagerWindow::body(short).h, 1);
}

/// Select a manager entry by `path`, avoiding assumptions about filesystem enumeration order.
fn select(manager: &mut ManagerWindow, path: &Path) {
    assert!(manager.select_path(path));
}

/// A cut retargets the open buffer; a subsequent text edit invalidates undo for that transfer.
#[test]
fn manager_move_retargets_editor_and_edit_invalidates_transfer_undo() {
    let project = tempfile::tempdir().unwrap();
    let root = fs::canonicalize(project.path()).unwrap();
    let source = root.join("source.txt");
    let destination = root.join("destination");
    fs::write(&source, "saved").unwrap();
    fs::create_dir(&destination).unwrap();
    let mut editor = EditorWindow::new(Document::open(&source).unwrap());
    let mut manager = ManagerWindow::new(root.clone());
    select(&mut manager, &source);
    manager.toggle_mark();
    manager
        .capture_paths(manager.tree().marked.iter().cloned().collect(), true)
        .unwrap();
    select(&mut manager, &destination);
    let (changes, _, _) = manager.transfer(Transfer::Paste, &root, &editor.dirty_paths(), None);
    assert!(!changes.is_empty());
    assert!(editor.apply_path_changes(&changes));
    let moved = destination.join("source.txt");
    assert_eq!(editor.vim().doc.path.as_deref(), Some(moved.as_path()));
    assert!(!source.exists());
    assert_eq!(fs::read_to_string(&moved).unwrap(), "saved");

    let edit = editor.edit(|vim, register| vim.text("i!", register));
    assert_eq!(edit.changed_path.as_deref(), Some(moved.as_path()));
    manager.invalidate_history(edit.changed_path.as_deref().unwrap());
    let (changes, _, _) = manager.transfer(Transfer::Undo, &root, &editor.dirty_paths(), None);
    assert!(changes.is_empty());
    assert!(moved.exists());
    assert!(!source.exists());
    assert_eq!(editor.vim().doc.text, "!saved");
}

/// The manager receives dirty paths from the editing window and refuses a stale on-disk copy.
#[test]
fn unsaved_editor_buffers_guard_manager_transfers() {
    let project = tempfile::tempdir().unwrap();
    let root = fs::canonicalize(project.path()).unwrap();
    let source = root.join("source.txt");
    let destination = root.join("destination");
    fs::write(&source, "saved").unwrap();
    fs::create_dir(&destination).unwrap();
    let mut editor = EditorWindow::new(Document::open(&source).unwrap());
    let mut manager = ManagerWindow::new(root.clone());
    select(&mut manager, &source);
    manager.toggle_mark();
    manager
        .capture_paths(manager.tree().marked.iter().cloned().collect(), false)
        .unwrap();
    editor.edit(|vim, register| vim.text("i!", register));
    select(&mut manager, &destination);
    let (changes, _, _) = manager.transfer(Transfer::Paste, &root, &editor.dirty_paths(), None);
    assert!(changes.is_empty());
    assert!(!destination.join("source.txt").exists());
    assert_eq!(editor.vim().doc.text, "!saved");
    assert_eq!(fs::read_to_string(&source).unwrap(), "saved");
}

/// Manager activation returns a file-open request instead of acquiring editing state itself.
#[test]
fn manager_navigation_reports_the_selected_file_to_the_workspace() {
    let project = tempfile::tempdir().unwrap();
    for name in ["a.txt", "b.txt", "c.txt"] {
        fs::write(project.path().join(name), name).unwrap();
    }
    let mut manager = ManagerWindow::new(project.path().to_path_buf());
    manager.push_count(3);
    let count = manager.take_window_count().unwrap();
    manager.move_row(false, count);
    let path = manager
        .activate()
        .expect("expected an editor file-open request");
    assert_eq!(path.file_name().unwrap(), "c.txt");
    manager.move_edge(false);
    assert_eq!(manager.tree().selected, 0);
}
