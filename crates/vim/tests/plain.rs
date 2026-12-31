//! Public transitions and document operations shared by nonmodal and modal views.
use nanobug_document::Document;
use nanobug_vim::{Action, EditorCommand, Mode, Register, Vim};

#[test]
fn plain_rectangular_clipboard_distributes_lines_and_undoes_all_rows_once() {
    let mut vim = Vim::new(Document::new("abcd\nefgh\nijkl"));
    let mut register = Register::default();
    vim.key("l", &mut register);
    vim.key("Ctrl+v", &mut register);
    vim.text("ljj", &mut register);
    vim.set_vim_enabled(false, &mut register);
    assert_eq!(vim.selection_text().as_deref(), Some("bc\nfg\njk"));
    vim.paste_text("壹\n贰\n叁", &mut register);
    assert_eq!(vim.doc.text, "a壹d\ne贰h\ni叁l");
    vim.step_history(false, 1);
    assert_eq!(vim.doc.text, "abcd\nefgh\nijkl");
    assert!(!vim.doc.can_undo(false));
}

#[test]
fn plain_selection_direction_round_trips_including_the_empty_file_endpoint() {
    for (anchor, caret) in [(0, 7), (7, 0), (3, 7), (7, 3)] {
        let mut vim = Vim::new(Document::new("中文\n"));
        let mut register = Register::default();
        vim.set_vim_enabled(false, &mut register);
        vim.select_plain(anchor, caret);
        let expected = Some(anchor.min(caret)..anchor.max(caret));
        assert_eq!(vim.selection(), expected);
        for enabled in [true, false, true] {
            vim.set_vim_enabled(enabled, &mut register);
            assert_eq!(vim.selection(), expected);
            assert_eq!(vim.anchor < vim.doc.cursor, anchor < caret);
        }
        assert_eq!(vim.mode, Mode::Visual);
    }
}

#[test]
fn plain_disables_vim_entry_points_but_keeps_macros_marks_dot_and_ex_history() {
    let mut vim = Vim::new(Document::new("abcde"));
    let mut register = Register::default();
    vim.text(":echo 42", &mut register);
    vim.key("Enter", &mut register);
    vim.text("qalqlma0x", &mut register);
    assert_eq!(vim.doc.text, "bcde");
    assert_eq!(register.text, "a");
    vim.text("qb2d", &mut register);
    assert!(register.is_recording_macro() && vim.awaiting_key());
    vim.set_vim_enabled(false, &mut register);
    assert!(!register.is_recording_macro() && !vim.awaiting_key());
    vim.key(".", &mut register);
    vim.text("@a:q", &mut register);
    assert_eq!(vim.execute_ex_line("delete", &mut register), Action::None);
    assert!(vim.ex_failed());
    assert!(!vim.start_literal_input());
    for &cmd in EditorCommand::ALL {
        assert!(!vim.accepts_command(cmd), "{}", cmd.id);
        assert!(!vim.execute_background_edit(cmd), "{}", cmd.id);
    }
    assert_eq!(vim.doc.text, "bcde");
    assert_eq!(vim.doc.cursor, 0);
    vim.set_vim_enabled(true, &mut register);
    assert_eq!(register.text, "a");
    vim.key(":", &mut register);
    vim.key("Up", &mut register);
    assert_eq!(vim.command, "echo 42");
    vim.key("Escape", &mut register);
    vim.text("@a", &mut register);
    assert_eq!(vim.doc.cursor, 1);
    vim.text("0`a", &mut register);
    assert_eq!(vim.doc.cursor, 1);
    vim.key(".", &mut register);
    assert_eq!(vim.doc.text, "bde");
}

#[test]
fn consecutive_typing_groups_but_paste_caret_changes_and_redo_are_boundaries() {
    let mut vim = Vim::new(Document::new("abc"));
    let mut register = Register::default();
    vim.set_vim_enabled(false, &mut register);
    vim.commit_text("中", &mut register);
    vim.commit_text("文", &mut register);
    vim.paste_text("👩‍💻", &mut register);
    vim.commit_text("q", &mut register);
    vim.set_cursor(0);
    vim.commit_text("X", &mut register);
    for expected in ["中文👩‍💻qabc", "中文👩‍💻abc", "中文abc", "abc"] {
        vim.step_history(false, 1);
        assert_eq!(vim.doc.text, expected);
    }
    vim.step_history(true, 1);
    assert_eq!(vim.doc.text, "中文abc");
    vim.commit_text("!", &mut register);
    vim.step_history(false, 1);
    assert_eq!(vim.doc.text, "中文abc");
}

#[test]
fn text_replaces_each_shape_and_undo_restores_the_entire_selection_edit() {
    for (tokens, expected) in [
        (&["l", "l", "v", "h"][..], "a橙d\nefgh\nijkl"),
        (&["V", "j"], "橙ijkl"),
        (&["l", "Ctrl+v", "l", "j"], "a橙d\ne橙h\nijkl"),
    ] {
        let mut vim = Vim::new(Document::new("abcd\nefgh\nijkl"));
        let mut register = Register::default();
        vim.text("yy", &mut register);
        for key in tokens {
            vim.key(key, &mut register);
        }
        vim.set_vim_enabled(false, &mut register);
        vim.commit_text("橙", &mut register);
        assert_eq!(vim.doc.text, expected, "{tokens:?}");
        assert_eq!(vim.selection_mode(), None);
        assert_eq!(register.text, "abcd\n");
        vim.set_vim_enabled(true, &mut register);
        assert_eq!(vim.mode, Mode::Normal);
        vim.key("u", &mut register);
        assert_eq!(vim.doc.text, "abcd\nefgh\nijkl");
        assert!(!vim.doc.can_undo(false));
    }
}

#[test]
fn switching_twice_preserves_each_visual_shape_direction_and_bytes() {
    for (tokens, shape, rows) in [
        (&["v", "l", "l"][..], Mode::Visual, [0..3, 0..3]),
        (&["l", "l", "v", "h", "h"], Mode::Visual, [0..3, 0..3]),
        (&["V", "j"], Mode::VisualLine, [0..10, 0..10]),
        (&["j", "V", "k"], Mode::VisualLine, [0..10, 0..10]),
        (&["l", "Ctrl+v", "l", "j"], Mode::VisualBlock, [1..3, 6..8]),
        (
            &["j", "l", "l", "Ctrl+v", "k", "h"],
            Mode::VisualBlock,
            [1..3, 6..8],
        ),
    ] {
        let mut vim = Vim::new(Document::new("abcd\nefgh\nijkl"));
        let mut register = Register::default();
        for token in tokens {
            vim.key(token, &mut register);
        }
        assert_eq!(vim.mode, shape);
        let ends = (vim.anchor, vim.doc.cursor);
        for enabled in [false, false, true] {
            vim.set_vim_enabled(enabled, &mut register);
            assert_eq!(vim.mode, if enabled { shape } else { Mode::Plain });
            assert_eq!((vim.anchor, vim.doc.cursor), ends);
            for (row, bytes) in rows.iter().enumerate() {
                assert_eq!(
                    vim.selection_on_line(row).as_ref(),
                    Some(bytes),
                    "{tokens:?}"
                );
            }
            assert!(!vim.doc.can_undo(false));
        }
    }
}
