//! Public command operations compared with the same grammar on a real document.
use nanobug_document::Document;
use nanobug_vim::{Action, EditorCommand, Mode, Register, Vim};

#[test]
fn host_recording_keeps_the_event_that_exceeds_the_default_playback_limit() {
    use nanobug_vim::MacroInput;
    let mut vim = Vim::new(Document::new("abc"));
    let mut register = Register::default();
    execute(&mut vim, &mut register, "vim.macro.record");
    vim.key("a", &mut register);
    for _ in 0..10_000 {
        vim.record_macro_input(MacroInput::Key("l".into(), None), &mut register);
    }
    vim.record_macro_input(MacroInput::Timeout, &mut register);
    execute(&mut vim, &mut register, "vim.macro.record");
    let mut frame = vim.take_macro_frame(Some('a'), &mut register).unwrap();
    for _ in 0..10_000 {
        assert!(matches!(
            frame.next_input(&mut vim),
            Some(MacroInput::Key(..))
        ));
    }
    assert!(matches!(
        frame.next_input(&mut vim),
        Some(MacroInput::Timeout)
    ));
    assert!(frame.finished());
}

fn execute(vim: &mut Vim, register: &mut Register, id: &str) {
    let command = EditorCommand::named(id).unwrap_or_else(|| panic!("unregistered {id}"));
    assert!(
        vim.accepts_command(command),
        "unexpected grammar position for {id}"
    );
    assert_eq!(
        vim.execute_command(command, register, &mut |_, _, _, _| None),
        Action::None
    );
}

#[test]
fn cancelling_an_argument_in_an_open_expression_keeps_its_draft_for_dot() {
    use nanobug_vim::MacroInput;
    let mut vim = Vim::new(Document::new("abcd"));
    let mut register = Register::default();
    execute(&mut vim, &mut register, "vim.macro.record");
    vim.key("a", &mut register);
    vim.record_macro_input(MacroInput::Key("Ctrl+k".into(), None), &mut register);
    vim.record_macro_input(MacroInput::CancelControl, &mut register);
    execute(&mut vim, &mut register, "vim.macro.record");
    let mut frame = vim.take_macro_frame(Some('a'), &mut register).unwrap();

    execute(&mut vim, &mut register, "vim.enter_insert");
    vim.commit_text("甲", &mut register);
    execute(&mut vim, &mut register, "vim.insert.register");
    vim.key("=", &mut register);
    vim.commit_text("6", &mut register);
    let Some(MacroInput::Key(key, _)) = frame.next_input(&mut vim) else {
        panic!("missing argument key");
    };
    vim.key(&key, &mut register);
    assert!(vim.awaiting_key());
    assert!(matches!(
        frame.next_input(&mut vim),
        Some(MacroInput::CancelControl)
    ));
    frame.cancel_command(&mut vim, &mut register);
    assert_eq!(vim.command, "6");
    assert!(!vim.awaiting_key());
    vim.commit_text("+3", &mut register);
    vim.key("Enter", &mut register);
    vim.key("Escape", &mut register);
    assert_eq!(vim.doc.text, "甲9abcd");
    vim.text("u0.", &mut register);
    assert_eq!(vim.doc.text, "甲9abcd");
}

#[test]
fn a_temporary_normal_command_starting_another_insert_owns_its_dot() {
    for (command, edited, repeated) in [
        ("i", "ABabcd tail", "ABabcd Btail"),
        ("cw", "AB tail", "AB B"),
    ] {
        let mut vim = Vim::new(Document::new("abcd tail"));
        let mut register = Register::default();
        vim.text("iA", &mut register);
        vim.key("Ctrl+o", &mut register);
        vim.text(command, &mut register);
        vim.text("B", &mut register);
        vim.key("Escape", &mut register);
        assert_eq!(vim.doc.text, edited, "{command}");
        vim.text("w.", &mut register);
        assert_eq!(vim.doc.text, repeated, "repeat {command}");
        assert_eq!(vim.mode, Mode::Normal);
    }
}

#[test]
fn a_temporary_normal_command_cannot_make_ex_repeatable() {
    let mut vim = Vim::new(Document::new("first\nsecond\nthird"));
    let mut register = Register::default();
    execute(&mut vim, &mut register, "vim.enter_insert");
    execute(&mut vim, &mut register, "vim.insert.once");
    execute(&mut vim, &mut register, "vim.open_ex");
    vim.commit_text("delete", &mut register);
    execute(&mut vim, &mut register, "vim.prompt.submit");
    assert_eq!(vim.mode, Mode::Insert);
    execute(&mut vim, &mut register, "vim.leave_mode");
    assert_eq!(vim.doc.text, "second\nthird");
    execute(&mut vim, &mut register, "vim.repeat");
    assert_eq!(vim.doc.text, "second\nthird");
}

#[test]
fn temporary_host_actions_do_not_interrupt_the_repeated_insert() {
    for (command, request) in [
        ("gt", Action::TabNavigate(1, None)),
        ("2gT", Action::TabNavigate(-1, Some(2))),
        ("gf", Action::OpenFile("Aabcd".into(), None)),
        ("q:", Action::CommandWindow(':')),
        ("ZQ", Action::Close(true)),
    ] {
        let mut vim = Vim::new(Document::new("abcd"));
        let mut register = Register::default();
        vim.text("iA", &mut register);
        vim.key("Ctrl+o", &mut register);
        assert_eq!(vim.text(command, &mut register), request);
        assert_eq!(vim.mode, Mode::Insert);
        vim.text("B", &mut register);
        vim.key("Escape", &mut register);
        assert_eq!(vim.doc.text, "ABabcd");
        assert_eq!(vim.mode, Mode::Normal);
        for (input, expected) in [("u0.", "ABabcd"), ("u02.", "ABABabcd")] {
            let action = vim.text(input, &mut register);
            assert_eq!(
                (vim.doc.text.as_str(), vim.mode, action),
                (expected, Mode::Normal, Action::None),
                "{command} {input}"
            );
        }
        vim.key("u", &mut register);
        assert_eq!(vim.doc.text, "abcd");
    }
}

#[test]
fn temporary_navigation_and_cancelled_find_keep_the_replace_backspace_boundary() {
    for start in ["RA", "gRA"] {
        for command in ["gt", "f"] {
            let mut vim = Vim::new(Document::new("abcd"));
            let mut register = Register::default();
            vim.text(start, &mut register);
            vim.key("Ctrl+o", &mut register);
            vim.text(command, &mut register);
            if command == "f" {
                vim.key("Escape", &mut register);
            }
            assert_eq!(vim.mode, Mode::Replace);
            vim.key("Backspace", &mut register);
            vim.key("Escape", &mut register);
            assert_eq!(vim.doc.text, "Abcd", "{start} {command}");
            assert_eq!(vim.text("u0.", &mut register), Action::None);
            assert_eq!(vim.doc.text, "Abcd", "repeat {start} {command}");
            assert_eq!(vim.mode, Mode::Normal);
        }
    }
}

#[test]
fn temporary_path_lookup_cannot_open_a_new_target_during_dot() {
    let mut vim = Vim::new(Document::new("!\nother.txt"));
    let mut register = Register::default();
    vim.text("i[", &mut register);
    vim.key("Ctrl+o", &mut register);
    // The command finds no file on this line, but the next line contains one.
    assert_eq!(vim.text("gf", &mut register), Action::None);
    vim.text("]", &mut register);
    vim.key("Escape", &mut register);
    assert_eq!(vim.doc.text, "[]!\nother.txt");
    let action = vim.text("j0.", &mut register);
    assert_eq!(
        (vim.doc.text.as_str(), vim.mode, action),
        ("[]!\n[]other.txt", Mode::Normal, Action::None)
    );
    vim.key("u", &mut register);
    assert_eq!(vim.doc.text, "[]!\nother.txt");
}

fn check_deferred_insert(
    command: &str,
    request: Action,
    complete: fn(&mut Vim, &mut Register) -> Action,
    cancel: fn(&mut Vim, &mut Register),
) {
    let mut vim = Vim::new(Document::new("abcd"));
    let mut register = Register::default();
    vim.text("iA", &mut register);
    vim.key("Ctrl+o", &mut register);
    assert_eq!(vim.text(command, &mut register), request);
    assert_eq!(vim.doc.text, "Aabcd");
    assert_eq!(complete(&mut vim, &mut register), Action::None);
    assert_eq!(vim.mode, Mode::Insert);
    vim.text("B", &mut register);
    vim.key("Escape", &mut register);
    assert_eq!(vim.doc.text, "ABabcd");
    for (interrupt, expected) in [(false, "ABabcd"), (true, "Aabcd")] {
        assert_eq!(vim.text("u0.", &mut register), request);
        assert_eq!(vim.doc.text, "Aabcd");
        if interrupt {
            cancel(&mut vim, &mut register);
        }
        // A late reply after cancellation must not play the rest of the frame.
        assert_eq!(complete(&mut vim, &mut register), Action::None);
        assert_eq!(vim.doc.text, expected);
        assert_eq!(vim.mode, Mode::Normal);
    }
    vim.key("u", &mut register);
    assert_eq!(vim.doc.text, "abcd");
}

#[test]
fn temporary_sleep_resumes_insert_before_repeating_the_remaining_text() {
    check_deferred_insert(
        "gs",
        Action::Sleep(1),
        |vim, register| vim.resume_sleep(register, &mut |_, _, _, _| None),
        |vim, _| vim.interrupt_sleep(),
    );
}

#[test]
fn temporary_syntax_motion_resumes_insert_before_repeating_the_remaining_text() {
    check_deferred_insert(
        "yan",
        Action::SyntaxSelection,
        |vim, register| {
            let version = (vim.doc.opening, vim.doc.revision);
            let nodes = std::sync::Arc::from([0..5, 1..5]);
            let action = vim.apply_syntax_selection(version, nodes, register);
            assert_eq!(register.text, "abcd");
            action
        },
        |vim, register| {
            let stale = (vim.doc.opening, vim.doc.revision + 1);
            vim.apply_syntax_selection(stale, std::sync::Arc::from([]), register);
        },
    );
}

#[test]
fn temporary_macro_finishes_its_own_motion_before_insert_resumes() {
    for (interrupt, expected) in [(false, "AaBbcd"), (true, "ABabcd")] {
        let mut vim = Vim::new(Document::new("abcd"));
        let mut register = Register::default();
        register.text = "gsl".into();
        vim.text("iA", &mut register);
        vim.key("Ctrl+o", &mut register);
        assert_eq!(vim.text("@\"", &mut register), Action::Sleep(1));
        if interrupt {
            vim.interrupt_sleep();
            assert_eq!(vim.mode, Mode::Insert);
        }
        assert_eq!(
            vim.resume_sleep(&mut register, &mut |_, _, _, _| None),
            Action::None
        );
        assert_eq!(vim.mode, Mode::Insert);
        vim.text("B", &mut register);
        vim.key("Escape", &mut register);
        assert_eq!(vim.doc.text, expected);
        vim.key("u", &mut register);
        assert_eq!(vim.doc.text, "abcd");
    }
}

#[test]
fn a_stale_syntax_reply_stops_the_macro_and_returns_to_the_callers_insert() {
    let mut vim = Vim::new(Document::new("abcd"));
    let mut register = Register::default();
    register.text = "yanx".into();
    vim.text("iA", &mut register);
    vim.key("Ctrl+o", &mut register);
    assert_eq!(vim.text("@\"", &mut register), Action::SyntaxSelection);
    let version = (vim.doc.opening, vim.doc.revision);
    for reply in [(version.0, version.1 + 1), version] {
        let nodes = std::sync::Arc::from([0..5, 1..5]);
        assert_eq!(
            vim.apply_syntax_selection(reply, nodes, &mut register),
            Action::None
        );
        assert_eq!(vim.mode, Mode::Insert);
        assert_eq!(vim.doc.text, "Aabcd");
    }
    vim.text("B", &mut register);
    vim.key("Escape", &mut register);
    assert_eq!(vim.doc.text, "ABabcd");
}

#[test]
fn leaving_vim_during_a_temporary_syntax_request_keeps_the_visible_caret() {
    let mut vim = Vim::new(Document::new("abcd"));
    let mut register = Register::default();
    vim.text("AX", &mut register);
    vim.key("Ctrl+o", &mut register);
    assert_eq!(vim.text("yan", &mut register), Action::SyntaxSelection);
    let caret = vim.doc.cursor;
    vim.set_vim_enabled(false, &mut register);
    assert_eq!(vim.doc.cursor, caret);
    assert_eq!(vim.mode, Mode::Plain);
    vim.set_vim_enabled(true, &mut register);
    assert_eq!(vim.mode, Mode::Normal);
    assert!(vim.syntax_selection_request().is_none());
}

#[test]
fn temporary_normal_command_keeps_the_whole_insert_change_for_dot() {
    for (argument, expected) in [("c", "甲ab+cd"), ("Escape", "甲+abcd")] {
        let mut vim = Vim::new(Document::new("abcd"));
        let mut register = Register::default();
        execute(&mut vim, &mut register, "vim.enter_insert");
        vim.commit_text("甲", &mut register);
        execute(&mut vim, &mut register, "vim.insert.once");
        execute(&mut vim, &mut register, "vim.motion.find");
        vim.key(argument, &mut register);
        assert_eq!(vim.mode, Mode::Insert);
        vim.commit_text("+", &mut register);
        execute(&mut vim, &mut register, "vim.leave_mode");
        assert_eq!(vim.doc.text, expected, "{argument}");
        vim.key("u", &mut register);
        assert_eq!(vim.doc.text, "abcd", "undo {argument}");
        vim.text("0.", &mut register);
        assert_eq!(vim.doc.text, expected, "repeat {argument}");
    }
}

#[test]
fn insert_undo_control_and_select_actions_are_semantic_commands() {
    let mut vim = Vim::new(Document::new("old"));
    let mut register = Register::default();
    execute(&mut vim, &mut register, "vim.enter_insert");
    vim.commit_text("one", &mut register);
    execute(&mut vim, &mut register, "vim.insert.control");
    execute(&mut vim, &mut register, "vim.insert.undo_break");
    vim.commit_text("two", &mut register);
    execute(&mut vim, &mut register, "vim.insert.completion");
    execute(&mut vim, &mut register, "vim.complete.cancel");
    execute(&mut vim, &mut register, "vim.leave_mode");
    assert_eq!(vim.doc.text, "onetwoold");
    vim.key("u", &mut register);
    assert_eq!(vim.doc.text, "oneold");
    execute(&mut vim, &mut register, "vim.motion.line_start");
    execute(&mut vim, &mut register, "vim.select.character");
    execute(&mut vim, &mut register, "vim.select.right");
    execute(&mut vim, &mut register, "vim.select.delete");
    assert_eq!(vim.doc.text, "eold");
    assert_eq!(register.text, "on");
}

#[test]
fn a_new_dot_count_replaces_all_previous_counts_in_a_named_register_change() {
    let mut vim = Vim::new(Document::new("1 2 3 4 5 6 7 8 9 10 11 12 13 14 15"));
    let mut register = Register::default();
    execute(&mut vim, &mut register, "vim.select_register");
    vim.key("a", &mut register);
    vim.key("2", &mut register);
    execute(&mut vim, &mut register, "vim.operator.delete");
    vim.key("3", &mut register);
    execute(&mut vim, &mut register, "vim.motion.word_forward");
    assert_eq!(vim.doc.text, "7 8 9 10 11 12 13 14 15");
    vim.key("2", &mut register);
    execute(&mut vim, &mut register, "vim.repeat");
    assert_eq!(vim.doc.text, "9 10 11 12 13 14 15");
    assert_eq!(register.text, "7 8 ");
}

#[test]
fn grouped_non_motion_commands_are_not_valid_operator_suffixes() {
    let mut vim = Vim::new(Document::new("first\nsecond\nthird\nfourth"));
    let mut register = Register::default();
    execute(&mut vim, &mut register, "vim.prefix.go");
    execute(&mut vim, &mut register, "vim.join_without_space");
    assert_eq!(vim.doc.text, "firstsecond\nthird\nfourth");
    vim.key("u", &mut register);
    vim.key("3", &mut register);
    execute(&mut vim, &mut register, "vim.fold.create_lines");
    assert!(vim.doc.display_rows() < 4);
    execute(&mut vim, &mut register, "vim.prefix.view");
    execute(&mut vim, &mut register, "vim.fold.open_all");
    assert_eq!(vim.doc.display_rows(), 4);
    execute(&mut vim, &mut register, "vim.operator.delete");
    for id in [
        "vim.fold.create_lines",
        "vim.join",
        "vim.put_after",
        "vim.leave_and_save",
        "vim.scroll.half_down",
        "vim.jump_older",
        "vim.enter_insert",
        "vim.open_ex",
    ] {
        let command = EditorCommand::named(id).unwrap();
        assert!(!command.can_follow(vim.pending_operator().unwrap()), "{id}");
        assert!(!vim.accepts_command(command), "{id}");
    }
    execute(&mut vim, &mut register, "vim.motion.down");
    assert_eq!(vim.doc.text, "third\nfourth");
}

#[test]
fn insertion_and_prompt_actions_preserve_text_grouping_abbreviations_and_history() {
    let mut vim = Vim::new(Document::new("bar"));
    let mut register = Register::default();
    vim.text(":iabbrev xx 示例", &mut register);
    vim.key("Enter", &mut register);
    execute(&mut vim, &mut register, "vim.enter_insert");
    vim.commit_text("xx", &mut register);
    execute(&mut vim, &mut register, "vim.insert.newline");
    vim.commit_text("😀x", &mut register);
    execute(&mut vim, &mut register, "vim.insert.backspace");
    execute(&mut vim, &mut register, "vim.leave_mode");
    assert_eq!(vim.doc.text, "示例\n😀bar");
    vim.key("u", &mut register);
    assert_eq!(vim.doc.text, "bar");
    execute(&mut vim, &mut register, "vim.repeat");
    assert_eq!(vim.doc.text, "示例\n😀bar");
    execute(&mut vim, &mut register, "vim.open_ex");
    vim.commit_text("%s/bar/foo/x", &mut register);
    execute(&mut vim, &mut register, "vim.prompt.backspace");
    execute(&mut vim, &mut register, "vim.prompt.submit");
    assert_eq!(vim.doc.text, "示例\n😀foo");
    execute(&mut vim, &mut register, "vim.open_ex");
    execute(&mut vim, &mut register, "vim.prompt.previous");
    assert_eq!(vim.command, "%s/bar/foo/");
    execute(&mut vim, &mut register, "vim.leave_mode");
    execute(&mut vim, &mut register, "vim.motion.search");
    vim.commit_text("foo", &mut register);
    execute(&mut vim, &mut register, "vim.prompt.submit");
    assert_eq!(&vim.doc.text[vim.doc.cursor..], "foo");
}

#[test]
fn multi_mode_commands_use_typed_arguments_and_semantic_dot() {
    let mut vim = Vim::new(Document::new("red green blue\nsecond line"));
    let mut register = Register::default();
    execute(&mut vim, &mut register, "vim.select_register");
    vim.key("a", &mut register);
    execute(&mut vim, &mut register, "vim.operator.change");
    execute(&mut vim, &mut register, "vim.object.inner_word");
    vim.commit_text("橙", &mut register);
    execute(&mut vim, &mut register, "vim.leave_mode");
    assert_eq!(vim.doc.text, "橙 green blue\nsecond line");
    assert_eq!(register.text, "red");
    execute(&mut vim, &mut register, "vim.motion.word_forward");
    execute(&mut vim, &mut register, "vim.repeat");
    assert_eq!(vim.doc.text, "橙 橙 blue\nsecond line");
    assert_eq!(register.text, "green");
    execute(&mut vim, &mut register, "vim.selection.line");
    execute(&mut vim, &mut register, "vim.selection.uppercase");
    assert_eq!(vim.doc.text, "橙 橙 BLUE\nsecond line");
    execute(&mut vim, &mut register, "vim.enter_insert");
    vim.commit_text("字", &mut register);
    execute(&mut vim, &mut register, "vim.leave_mode");
    assert_eq!(vim.doc.text, "字橙 橙 BLUE\nsecond line");
    execute(&mut vim, &mut register, "vim.replace_char");
    vim.commit_text("新", &mut register);
    assert_eq!(vim.doc.text, "新橙 橙 BLUE\nsecond line");
    execute(&mut vim, &mut register, "vim.delete_line");
    assert_eq!(vim.doc.text, "second line");
    assert!(register.linewise);
    assert_eq!(register.text, "新橙 橙 BLUE\n");
    execute(&mut vim, &mut register, "vim.put_before");
    assert_eq!(vim.doc.text, "新橙 橙 BLUE\nsecond line");
    execute(&mut vim, &mut register, "vim.open_ex");
    assert_eq!(vim.mode, Mode::Command);
    execute(&mut vim, &mut register, "vim.leave_mode");
    assert_eq!(vim.mode, Mode::Normal);
}

#[test]
fn command_prefixes_preserve_combined_count_shape_and_text_object() {
    for (actions, native) in [
        (
            &["operator.delete", "object.inner", "object.inner_word"][..],
            "diw",
        ),
        (
            &["operator.yank", "object.around", "object.around_paragraph"],
            "yap",
        ),
        (&["operator.change", "object.inner_parentheses"], "ci("),
        (
            &["operator.delete", "prefix.go", "motion.first_line"],
            "dgg",
        ),
        (
            &["operator.delete", "selection.line", "motion.word_end"],
            "dVe",
        ),
        (&["operator.yank", "motion.paragraph_next"], "y}"),
        (
            &["prefix.go", "operator.uppercase", "motion.last_line"],
            "gUG",
        ),
        (&["operator.delete", "motion.screen_end"], "dg$"),
        (&["operator.delete", "motion.next_method"], "d]m"),
    ] {
        let source = "alpha\n\n(beta gamma)\nwords\nfn main() {\n    }\nmore\n";
        let mut expected = Vim::new(Document::new(source));
        let mut actual = Vim::new(Document::new(source));
        let mut expected_register = Register::default();
        let mut register = Register::default();
        expected.text("3Gl2", &mut expected_register);
        actual.text("3Gl2", &mut register);
        expected.text(native, &mut expected_register);
        for id in actions {
            execute(&mut actual, &mut register, &format!("vim.{id}"));
        }
        assert_eq!(actual.doc.text, expected.doc.text, "{native}");
        assert_eq!(actual.doc.cursor, expected.doc.cursor, "{native}");
        assert_eq!(actual.mode, expected.mode, "{native}");
        assert_eq!(register.text, expected_register.text, "{native}");
        assert_eq!(register.linewise, expected_register.linewise, "{native}");
        assert!(!actual.awaiting_key());
    }
}

#[test]
fn commanded_operator_motion_keeps_counts_registers_dot_and_undo() {
    let source = "one two three four five six seven eight nine ten";
    let mut vim = Vim::new(Document::new(source));
    let mut register = Register::default();
    vim.text("\"a2", &mut register);
    execute(&mut vim, &mut register, "vim.operator.delete");
    vim.key("3", &mut register);
    execute(&mut vim, &mut register, "vim.motion.word_forward");
    assert_eq!(vim.doc.text, "seven eight nine ten");
    assert_eq!(register.text, "one two three four five six ");
    assert!(!register.linewise);
    vim.text("2.", &mut register);
    assert_eq!(vim.doc.text, "nine ten");
    vim.key("u", &mut register);
    assert_eq!(vim.doc.text, "seven eight nine ten");
    vim.key("u", &mut register);
    assert_eq!(vim.doc.text, source);
    assert_eq!(vim.mode, Mode::Normal);
    assert!(!vim.awaiting_key());
}

#[test]
fn every_operator_uses_native_geometry_for_moves_objects_and_repeated_lines() {
    for (id, prefix, repeated) in [
        ("delete", "d", "d"),
        ("change", "c", "c"),
        ("yank", "y", "y"),
        ("indent", ">", ">"),
        ("outdent", "<", "<"),
        ("reindent", "=", "="),
        ("filter", "!", "!"),
        ("lowercase", "gu", "u"),
        ("uppercase", "gU", "U"),
        ("swap_case", "g~", "~"),
        ("rot13", "g?", "?"),
        ("format", "gq", "q"),
        ("format_keep", "gw", "w"),
        ("comment", "gc", "c"),
        ("user", "g@", "@"),
        ("fold", "zf", "zf"),
        ("trim_yank", "zy", "y"),
    ] {
        let op = format!("vim.operator.{id}");
        for (motion, suffix) in [
            ("vim.motion.word_forward", "w"),
            ("vim.object.inner_word", "iw"),
            ("vim.motion.first_line", "gg"),
            (op.as_str(), repeated),
        ] {
            let source = "First line\n  Apple pear\nThird row\nFourth";
            let mut expected = Vim::new(Document::new(source));
            let mut actual = Vim::new(Document::new(source));
            let mut expected_register = Register::default();
            let mut register = Register::default();
            expected.text("j^2", &mut expected_register);
            actual.text("j^2", &mut register);
            expected.text(prefix, &mut expected_register);
            if prefix == "gw" && motion == "vim.motion.word_forward" {
                // gww is the repeated line operator. A separate movement alias
                // here has the same word target as the built-in Ctrl+Right.
                expected.key("Ctrl+Right", &mut expected_register);
            } else {
                expected.text(suffix, &mut expected_register);
            }
            execute(&mut actual, &mut register, &op);
            execute(&mut actual, &mut register, motion);
            let desc = format!("{prefix}{suffix}");
            assert_eq!(actual.doc.text, expected.doc.text, "{desc}");
            assert_eq!(actual.doc.cursor, expected.doc.cursor, "{desc}");
            assert_eq!(actual.mode, expected.mode, "{desc}");
            assert_eq!(actual.command, expected.command, "{desc}");
            assert_eq!(actual.awaiting_key(), expected.awaiting_key(), "{desc}");
            assert_eq!(register.text, expected_register.text, "{desc}");
            assert_eq!(register.linewise, expected_register.linewise, "{desc}");
            assert_eq!(
                actual.doc.display_rows(),
                expected.doc.display_rows(),
                "{desc}"
            );
        }
    }
}
