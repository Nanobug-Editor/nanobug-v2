//! Submission, history and replay through the same prompts used by the host.
use nanobug_document::Document;
use nanobug_vim::{Action, MacroInput, Register, ScriptProgram, Vim};

#[test]
fn execute_protects_commands_selected_from_expressions_before_history_or_diagnostics() {
    let mut vim = Vim::new(Document::new("aa"));
    let mut register = Register::default();
    vim.execute_ex_line("set verbose=16", &mut register);
    submit(&mut vim, &mut register, "s/a/b/");
    for line in [
        "exe (1 ? 'te DEMO_MARK' : 'echo 1')",
        "exe ['te DEMO_MARK'][0]",
        "execute #{item: 'te DEMO_MARK'}['item']",
        "exe ({'item': ['echo 1', '---te DEMO_MARK!']}['item'][-1])[3:-2]",
        "exe (['t'] + ['e'])[0] .. 'we'[1] .. (0 ? ' no' : ' DEMO_MARK')",
    ] {
        let mut program = ScriptProgram::compile(vim.script_lines(line, 1), None).unwrap();
        let command = program.next(&vim, &mut register, None).unwrap().unwrap();
        assert_eq!(command.text, "te DEMO_MARK", "{line}");
        vim.text("qa:", &mut register);
        vim.commit_text(line, &mut register);
        let visible = vim.command_display("", &register).0;
        let draft = vim.command_window_text(':', &register).0;
        // The local runner reports the need for a native window, with no host attached.
        assert_eq!(vim.key("Enter", &mut register), Action::None);
        vim.key("q", &mut register);
        assert_eq!(
            vim.command_window_text(':', &register).0,
            "s/a/b/\n",
            "{line}"
        );
        assert_eq!(draft, "s/a/b/\n", "{line}");
        assert!(!visible.contains("DEMO_MARK"), "{line}");
        assert!(!vim.message.contains("DEMO_MARK"));
        assert!(
            !register
                .input_mappings()
                .ex_messages(None, false)
                .text
                .contains("DEMO_MARK")
        );
        assert_eq!(vim.text("@:", &mut register), Action::None);
        assert_eq!(vim.doc.text, "ba");
        let Action::ShowListing(listing) = vim.execute_ex_line("registers a:", &mut register)
        else {
            panic!("expected a register listing")
        };
        assert!(!listing.contains("DEMO_MARK"), "{line}");
    }
}

#[test]
fn expression_macro_choices_stop_repeat_and_hide_both_finished_and_edited_drafts() {
    for (source, complete) in [
        (r#"(1 ? [":te DEMO_MARK\nx"][0] : "x")"#, true),
        (r#"#{keys: ":te DEMO_MARK\nx"}["keys""#, false),
        (r#"g:missing ? ":te DEMO_MARK\nx" : "x""#, false),
        (r#"(":exe " .. "['te DEMO_MARK'][0]\nx")"#, true),
        (
            r#"':echo 1 | ' .. trim('echo 2 | te DEMO_MARK') .. "\nx""#,
            true,
        ),
        (
            r#"':echo 1 | ' .. trim('echo 2 | te DEMO_MARK') .. ("#,
            false,
        ),
    ] {
        let mut vim = Vim::new(Document::new("abcd"));
        let mut register = Register::default();
        vim.text("@='x'", &mut register);
        vim.key("Enter", &mut register);
        assert_eq!(vim.doc.text, "bcd");
        vim.text("qa@=", &mut register);
        vim.commit_text(source, &mut register);
        assert!(
            !vim.command_display("", &register).0.contains("DEMO_MARK"),
            "{source}"
        );
        assert_eq!(vim.command_window_text('=', &register).0, "'x'\n");
        assert_eq!(vim.key("Enter", &mut register), Action::None);
        if !complete {
            assert!(!vim.message.is_empty());
        }
        assert!(!vim.message.contains("DEMO_MARK"));
        vim.text("q@@", &mut register);
        assert_eq!(vim.doc.text, "bcd");
        assert_eq!(vim.command_window_text('=', &register).0, "'x'\n");
        let Action::ShowListing(listing) = vim.execute_ex_line("registers a=", &mut register)
        else {
            panic!("expected a register listing")
        };
        assert!(!listing.contains("DEMO_MARK"), "{source}");
    }
}

#[test]
fn a_trailing_syntax_error_keeps_earlier_command_operands_out_of_history() {
    let mut vim = Vim::new(Document::new("aa"));
    let mut register = Register::default();
    vim.execute_ex_line("set verbose=16", &mut register);
    for line in [
        "exe ['te DEMO_MARK'][0] .. @",
        "exe ('t' .. 'e DEMO_MARK') .. (",
        "exe (1 ? 't' .. 'e DEMO_MARK' : )",
        "exe ('te DEMO_MARK') .. #",
        "exe ('t' .. ['e DEMO_MARK'][0]) .. @",
        "exe (1 ? ['t'][0] .. 'e DEMO_MARK' : )",
    ] {
        vim.key(":", &mut register);
        vim.commit_text(line, &mut register);
        let visible = vim.command_display("", &register).0;
        assert!(
            vim.command_window_text(':', &register).0.is_empty(),
            "{line}"
        );
        assert_eq!(vim.key("Enter", &mut register), Action::None);
        assert!(vim.ex_failed() && !vim.message.is_empty() && !vim.message.contains("DEMO_MARK"));
        assert!(!visible.contains("DEMO_MARK"), "{line}");
        assert!(
            vim.command_window_text(':', &register).0.is_empty(),
            "{line}"
        );
        let mappings = register.input_mappings();
        assert!(!mappings.last_ex_diagnostic().contains("DEMO_MARK"));
        assert!(!mappings.ex_messages(None, false).text.contains("DEMO_MARK"));
    }
}

#[test]
fn ordinary_choices_remain_editable_and_recordable_during_character_input() {
    for line in [
        "exe (1 ? 'echo ''te ordinary''' : 'echo 2')",
        "exe ['echo ''te ordinary'''][0]",
        "exe #{cmd: 'echo ''te ordinary'''}['cmd']",
        r#"exe "echo '" .. ['te ordinary'][0] .. "'""#,
    ] {
        let mut vim = Vim::new(Document::new("abcd"));
        let mut register = Register::default();
        vim.text("qa:", &mut register);
        for ch in line.chars() {
            vim.key(&ch.to_string(), &mut register);
            assert!(!vim.protected_ex_draft(&register), "{}", vim.command);
        }
        vim.key("Enter", &mut register);
        assert_eq!(vim.message, "te ordinary");
        vim.text("xqu0@a", &mut register);
        assert_eq!(vim.doc.text, "bcd", "{line}");
        vim.key(":", &mut register);
        vim.key("Up", &mut register);
        assert_eq!(vim.command, line);
    }
}

#[test]
fn over_budget_drafts_stay_private_until_cancelled() {
    let mut vim = Vim::new(Document::new("aa"));
    let mut register = Register::default();
    for line in [
        format!(
            "exe {}'t' .. 'e DEMO_MARK'{}",
            "(".repeat(90),
            ")".repeat(90)
        ),
        format!(
            "exe ['echo 1', {} 'te DEMO_MARK'][g:key]",
            "'echo 2',".repeat(40)
        ),
        format!("exe '{}te DEMO_MARK'", " ".repeat(65536)),
        format!("exe split('{}', '~')", "echo 1~".repeat(40)),
        "exe repeat('echo 1 | ', 9223372036854775807)".into(),
    ] {
        vim.key(":", &mut register);
        vim.commit_text(&line, &mut register);
        assert!(vim.command_window_text(':', &register).0.is_empty());
        assert!(!vim.command_display("", &register).0.contains("DEMO_MARK"));
        vim.key("Escape", &mut register);
    }
    submit(&mut vim, &mut register, "exe ['echo 1'][0]");
    assert_eq!(
        vim.command_window_text(':', &register).0,
        "exe ['echo 1'][0]\n"
    );
}

#[test]
fn oversized_join_drafts_are_masked_and_stop_recording_even_without_the_closers() {
    let mut vim = Vim::new(Document::new("abcd"));
    let mut register = Register::default();
    for line in [
        "exe join(repeat(['x'], 300), repeat(' ', 9000))",
        "exe join(repeat(['x'], 300), repeat(' ', 9000",
    ] {
        vim.text("qal:", &mut register);
        vim.commit_text(line, &mut register);
        assert!(
            vim.command_window_text(':', &register).0.is_empty(),
            "{line}"
        );
        assert!(!vim.command_display("", &register).0.contains("9000"));
        vim.key("Escape", &mut register);
        vim.text("xqu0@a", &mut register);
        assert_eq!(vim.doc.text, "abcd");
        assert_eq!(vim.doc.cursor, 1);
        vim.key("0", &mut register);
    }
    // 987,000 bytes of plain text still fit with the inputs and the quoted-size estimate.
    let near_limit = "exe join(repeat(['x'], 300), repeat(' ', 3300))";
    assert!(!vim.protected_ex_input(near_limit, &register));
    let short = "exe join(['echo', '42'])";
    submit(&mut vim, &mut register, short);
    assert_eq!(vim.message, "42");
    assert_eq!(
        vim.command_window_text(':', &register).0,
        format!("{short}\n")
    );
}

#[test]
fn failed_large_execute_submissions_stay_out_of_history_and_live_echo_keeps_its_error() {
    let mut vim = Vim::new(Document::new("abcd"));
    let mut register = Register::default();
    let source = "join(repeat(['x'], 300), repeat(' ', 9000))";
    submit(&mut vim, &mut register, &format!("exe {source}"));
    assert!(vim.ex_failed());
    assert!(vim.command_window_text(':', &register).0.is_empty());
    vim.text("@=", &mut register);
    vim.commit_text(source, &mut register);
    assert!(!vim.command_display("", &register).0.contains("9000"));
    assert!(vim.command_window_text('=', &register).0.is_empty());
    vim.key("Escape", &mut register);
    vim.execute_ex_line(&format!("echo {source}"), &mut register);
    assert!(vim.ex_failed() && vim.message.contains("Expression result is too large"));
    assert_eq!(vim.doc.text, "abcd");
}

#[test]
fn thirty_two_candidates_fit_and_the_next_requires_protection() {
    let vim = Vim::new(Document::new(""));
    let register = Register::default();
    assert!(!vim.protected_ex_input("exe split(repeat('x~', 32), '~')", &register));
    assert!(vim.protected_ex_input("exe split(repeat('x~', 33), '~')", &register));
}

#[test]
fn repeating_long_decimal_renderings_exhausts_inspection_before_prefix_recovery() {
    let vim = Vim::new(Document::new(""));
    let register = Register::default();
    // Vim displays this finite Float in full decimal notation.
    assert!(vim.protected_ex_input("exe repeat(1.0e308, 7000)", &register));
    assert!(!vim.protected_ex_input("exe repeat(1.0e308, 2)", &register));
}

#[test]
fn list_concatenation_over_the_item_limit_cannot_fall_back_to_a_short_draft() {
    let vim = Vim::new(Document::new(""));
    let register = Register::default();
    assert!(vim.protected_ex_input("exe [''] + repeat([''], 65536)", &register));
    assert!(!vim.protected_ex_input("exe ([''] + repeat([''], 10))[0]", &register));
}

#[test]
fn selecting_one_item_does_not_erase_the_cost_of_a_large_intermediate_collection() {
    let vim = Vim::new(Document::new(""));
    let register = Register::default();
    for line in [
        "exe repeat([1.0e308], 7000)[0]",
        "exe repeat([''], 70000)[0]",
    ] {
        assert!(vim.protected_ex_input(line, &register), "{line}");
    }
    assert!(!vim.protected_ex_input("exe repeat(['echo 1'], 300)[0]", &register));
}

#[test]
fn adjacent_literals_in_a_malformed_draft_share_the_expression_budget() {
    let vim = Vim::new(Document::new(""));
    let register = Register::default();
    let line = format!("exe {}", "1.0e308 ".repeat(7000));
    assert!(vim.protected_ex_input(&line, &register));
    assert!(!vim.protected_ex_input("exe 1.0e308 1.0e308", &register));
}

#[test]
fn possible_function_results_share_the_budget_even_when_only_one_is_selected() {
    let vim = Vim::new(Document::new(""));
    let register = Register::default();
    // A dynamic call can yield individual words, their concatenation or a spaced phrase.
    let line = "exe Other([join(repeat(['x'], 10), repeat(' ', 1900)), 'x'])";
    assert!(vim.protected_ex_input(line, &register));
    assert!(!vim.protected_ex_input("exe Other(['echo', '1'])", &register));
}

#[test]
fn an_invalid_printf_suffix_cannot_hide_an_oversized_result_on_a_later_path() {
    let vim = Vim::new(Document::new(""));
    let register = Register::default();
    // A nonliteral split pattern projects the intact input, then its words.
    let line = r"exe len(split('x x', '\s\+')) == 1 ? 'echo 1' : printf('%s%z', repeat([1.0e308], 1400), 0)";
    assert!(vim.protected_ex_input(line, &register));
    assert!(!vim.protected_ex_input("exe printf('%s%z', 'echo 1', 0)", &register));
}

#[test]
fn execute_preserves_pipeline_segments_returned_by_scalar_functions() {
    let mut vim = Vim::new(Document::new("aa"));
    let mut register = Register::default();
    vim.execute_ex_line("set verbose=16", &mut register);
    submit(&mut vim, &mut register, "s/a/b/");
    let line = "exe 'echo 1 | ' .. trim('echo 2 | te DEMO_MARK')";
    let mut program = ScriptProgram::compile(vim.script_lines(line, 1), None).unwrap();
    for expected in ["echo 1", "echo 2", "te DEMO_MARK"] {
        let command = program.next(&vim, &mut register, None).unwrap().unwrap();
        assert_eq!(command.text, expected);
    }
    vim.text("qa:", &mut register);
    vim.commit_text(line, &mut register);
    let visible = vim.command_display("", &register).0;
    let draft = vim.command_window_text(':', &register).0;
    assert_eq!(vim.key("Enter", &mut register), Action::None);
    vim.key("q", &mut register);
    assert_eq!(vim.command_window_text(':', &register).0, "s/a/b/\n");
    assert_eq!(draft, "s/a/b/\n");
    assert!(vim.protected_ex_input(line, &register));
    assert!(!visible.contains("DEMO_MARK"));
    assert!(vim.ex_failed() && !vim.message.contains("DEMO_MARK"));
    assert!(
        !register
            .input_mappings()
            .ex_messages(None, false)
            .text
            .contains("DEMO_MARK")
    );
    assert_eq!(vim.text("@:", &mut register), Action::None);
    assert_eq!(vim.doc.text, "ba");
    let Action::ShowListing(listing) = vim.execute_ex_line("registers a:", &mut register) else {
        panic!("expected a register listing")
    };
    assert!(!listing.contains("DEMO_MARK"));
}

#[test]
fn split_patterns_protect_reconstructed_commands_but_not_quoted_messages() {
    let vim = Vim::new(Document::new("aa"));
    let mut register = Register::default();
    for source in [
        r"join(split('t.e DEMO_MARK', '\.'), '')",
        r"join(split('t[.]e DEMO_MARK', '\V[.]'), '')",
        r"join(split('t,;e DEMO_MARK', '[,;]\+'), '')",
        r"join(split('t123e DEMO_MARK', '[0-9]\+'), '')",
        r"split('skip::te DEMO_MARK', ':\+')[1]",
        r"join(split('t32e DEMO_MARK', '\d\+'), '')",
    ] {
        let line = format!("exe {source}");
        let mut program = ScriptProgram::compile(vim.script_lines(&line, 1), None).unwrap();
        let command = program.next(&vim, &mut register, None).unwrap().unwrap();
        assert_eq!(command.text, "te DEMO_MARK", "{line}");
        assert!(vim.protected_ex_input(&line, &register), "{line}");
        let quoted = format!(r#"exe "echo '" .. ({source}) .. "'""#);
        assert!(!vim.protected_ex_input(&quoted, &register), "{quoted}");
    }
}

#[test]
fn nested_text_operations_project_their_result_in_the_enclosing_ex_command() {
    let vim = Vim::new(Document::new(""));
    let mut register = Register::default();
    for source in [
        "tolower('ECHO 2 | TE ') .. 'DEMO_MARK'",
        "join(['echo 2', 'te DEMO_MARK'], ' | ')",
        "printf('%s | %se %s', 'echo 2', 't', 'DEMO_MARK')",
        "get(#{item: ['echo 2 | te DEMO_MARK!']}, 'item')[0][0:-2]",
        "trim(1 ? ' echo 2 | te DEMO_MARK ' : 'echo 2')",
        "repeat('echo 2 | te DEMO_MARK', 1)",
        "join(split('echo 2 | te DEMO_MARK'))",
        "join(split('echo 2~te DEMO_MARK', '~'), ' | ')",
        "split('ignore/echo 2 | te DEMO_MARK', '/')[1]",
        "get(split('ignore/echo 2 | te DEMO_MARK', '/'), -1)",
    ] {
        let line = format!("exe 'echo 1 | ' .. {source}");
        let mut program = ScriptProgram::compile(vim.script_lines(&line, 1), None).unwrap();
        for expected in ["echo 1", "echo 2", "te DEMO_MARK"] {
            let command = program.next(&vim, &mut register, None).unwrap().unwrap();
            assert_eq!(command.text, expected, "{line}");
        }
        assert!(vim.protected_ex_input(&line, &register), "{line}");
        let quoted = format!(r#"exe "echo '" .. ({source}) .. "'""#);
        assert!(!vim.protected_ex_input(&quoted, &register), "{quoted}");
    }
    for ordinary in [
        "exe 'echo ' .. string('a | te ordinary')",
        "exe get(['te ordinary', 'echo 2'], 1)",
        "exe 'echo ' .. len('a | te ordinary')",
        "exe 'echo ' .. Other('a | te ordinary')",
    ] {
        assert!(!vim.protected_ex_input(ordinary, &register), "{ordinary}");
    }
}

#[test]
fn incomplete_or_dynamic_calls_keep_visible_pipeline_segments_inside_their_context() {
    let mut vim = Vim::new(Document::new("abcd"));
    let mut register = Register::default();
    for line in [
        "exe 'echo 1 | ' .. repeat('echo 2 | te DEMO_MARK', g:count)",
        "exe 'echo 1 | ' .. get(#{}, g:name, 'echo 2 | te DEMO_MARK')",
        "exe 'echo 1 | ' .. get(#{x: 'echo 2 | te DEMO_MARK'}, g:name)",
        "exe 'echo 1 | ' .. printf(g:format, 'echo 2 | te DEMO_MARK')",
        r#"exe 'echo 1 | ' .. join(split('echo 2 | te DEMO_MARK', '\s\+'))"#,
        "exe 'echo 1 | ' .. trim('echo 2 | te DEMO_MARK",
        "exe 'echo 1 | ' .. trim('echo 2 | te DEMO_MARK') .. (",
        "exe 'echo 1 | ' .. trim('echo 2 | te DEMO_MARK') .. g:tail",
        "exe 'echo 1 | ' .. trim(g:flag ? 'echo 2 | te DEMO_MARK' : 'echo 3')",
        r#"exe 'echo 1 | ' .. trim("echo 2\nte DEMO_MARK")"#,
    ] {
        vim.text("qal:", &mut register);
        assert!(
            !vim.command_display(line, &register).0.contains("DEMO_MARK"),
            "{line}"
        );
        vim.commit_text(line, &mut register);
        assert!(vim.protected_ex_draft(&register), "{line}");
        assert!(vim.command_window_text(':', &register).0.is_empty());
        vim.key("Ctrl+u", &mut register);
        vim.key("Escape", &mut register);
        vim.text("xqu0@a", &mut register);
        assert_eq!(vim.doc.text, "abcd", "{line}");
        assert_eq!(vim.doc.cursor, 1);
        vim.key("0", &mut register);
        let Action::ShowListing(listing) = vim.execute_ex_line("registers a", &mut register) else {
            panic!("expected a register listing")
        };
        assert!(!listing.contains("DEMO_MARK"), "{line}");
    }
    for ordinary in [
        r#"exe "echo '" .. repeat('a | te ordinary', g:count) .. "'""#,
        r#"exe "echo '" .. get(#{}, g:name, 'a | te ordinary') .. "'""#,
        r#"exe "echo '" .. printf(g:format, 'a | te ordinary') .. "'""#,
        r#"exe "echo '" .. join(split('a | te ordinary', '\s\+')) .. "'""#,
        r#"exe "echo '" .. trim('a | te ordinary"#,
    ] {
        assert!(!vim.protected_ex_input(ordinary, &register), "{ordinary}");
    }
}

#[test]
fn typed_ordinary_function_results_with_quoted_bars_remain_recordable() {
    for line in [
        r#"exe "echo '" .. trim('a | te ordinary') .. "'""#,
        r#"exe "echo '" .. printf('%s | te ordinary', 'a') .. "'""#,
        r#"exe "echo '" .. join(['a', 'te ordinary'], ' | ') .. "'""#,
        r#"exe "echo '" .. get(#{text: 'a | te ordinary'}, 'text') .. "'""#,
    ] {
        let mut vim = Vim::new(Document::new("abcd"));
        let mut register = Register::default();
        vim.text("qa:", &mut register);
        for ch in line.chars() {
            vim.key(&ch.to_string(), &mut register);
            assert!(!vim.protected_ex_draft(&register), "{}", vim.command);
        }
        vim.key("Enter", &mut register);
        assert_eq!(vim.message, "a | te ordinary", "{line}");
        vim.text("xqu0@a", &mut register);
        assert_eq!(vim.doc.text, "bcd", "{line}");
        assert_eq!(
            vim.command_window_text(':', &register).0,
            format!("{line}\n")
        );
    }
}

#[test]
fn execute_call_arguments_are_considered_only_at_a_possible_command_position() {
    let vim = Vim::new(Document::new("aa"));
    let mut register = Register::default();
    for line in [
        "exe get(['te ' .. 'DEMO_MARK'], 0)",
        "exe trim('te DEMO_MARK')",
        "exe 'echo 1 | ' .. trim('te DEMO_MARK')",
        "exe join(['te', 'DEMO_MARK'])",
        "exe join(['t', 'e DEMO_MARK'], '')",
    ] {
        let mut program = ScriptProgram::compile(vim.script_lines(line, 1), None).unwrap();
        let mut command = program.next(&vim, &mut register, None).unwrap().unwrap();
        if command.text == "echo 1" {
            command = program.next(&vim, &mut register, None).unwrap().unwrap();
        }
        assert_eq!(command.text, "te DEMO_MARK");
        assert!(vim.protected_ex_input(line, &register), "{line}");
    }
    for line in [
        r#"exe "echo '" .. trim('te ordinary') .. "'""#,
        r#"exe "echo '" .. join(['te', 'ordinary']) .. "'""#,
        r#"exe "echo '" .. get(['te ordinary'], 0) .. "'""#,
    ] {
        assert!(!vim.protected_ex_input(line, &register), "{line}");
    }
}

#[test]
fn dynamic_command_names_keep_visible_operands_out_of_drafts_and_recordings() {
    let mut vim = Vim::new(Document::new("abcd"));
    let mut register = Register::default();
    for line in [
        "exe g:action .. ' DEMO_MARK'",
        "exe 'echo 1 | ' .. CommandName() .. ' DEMO_MARK'",
        "exe printf('%s %s', getreg('a'), 'DEMO_MARK')",
        "exe join([g:action, 'DEMO_MARK'])",
        "exe g:action .. '+DEMO_MARK'",
    ] {
        vim.text("qa:", &mut register);
        assert!(
            !vim.command_display(line, &register).0.contains("DEMO_MARK"),
            "{line}"
        );
        vim.commit_text(line, &mut register);
        assert!(vim.protected_ex_draft(&register), "{line}");
        assert!(vim.command_window_text(':', &register).0.is_empty());
        vim.key("Escape", &mut register);
        vim.key("q", &mut register);
        let Action::ShowListing(text) = vim.execute_ex_line("registers a", &mut register) else {
            panic!("expected a register listing")
        };
        assert!(!text.contains("DEMO_MARK"), "{line}");
    }
    for line in [
        "exe g:action",
        "exe 'echo ' .. g:action .. ' ordinary'",
        r#"exe "echo '" .. CommandName() .. " ordinary'""#,
    ] {
        assert!(!vim.protected_ex_input(line, &register), "{line}");
    }
}

#[test]
fn unresolved_choices_keep_literal_commands_in_context_without_reading_editor_state() {
    let mut vim = Vim::new(Document::new("aa"));
    let mut register = Register::default();
    for line in [
        "exe (g:choice ? 'te DEMO_MARK' : 'echo 1')",
        "exe (g:choice ? 'echo 1' : 't' .. 'e DEMO_MARK')",
        "exe (g:choice ? 't' : 'echo ') .. 'e DEMO_MARK'",
        "exe ['echo 1', 'te DEMO_MARK'][@a]",
        "exe #{a: 'echo 1', b: 'te DEMO_MARK'}[Choose()]",
        "exe ['echo 1', 'te DEMO_MARK'][g:first:][0]",
        "exe ('..te DEMO_MARK'[g:start:])",
        "exe (g:prefix .. ['te DEMO_MARK'][0] .. g:suffix)",
        "exe (g:prefix .. ' | ' .. ('t' .. ['e DEMO_MARK'][0]))",
        "exe ['te DEMO_MARK'][0] .. &verbosefile",
        "exe 't' .. Other() .. 'e DEMO_MARK'",
        "exe (g:flag ? '2pb!+DEMO_MARK' : 'echo 1')",
    ] {
        vim.key(":", &mut register);
        vim.commit_text(line, &mut register);
        assert!(
            !vim.command_display("", &register).0.contains("DEMO_MARK"),
            "{line}"
        );
        assert!(
            vim.command_window_text(':', &register).0.is_empty(),
            "{line}"
        );
        vim.key("Escape", &mut register);
    }
    for ordinary in [
        "exe g:command",
        "exe 'echo ' .. (g:option ? '1' : '2')",
        "exe (g:flag ? 'echo ''te ordinary''' : 'echo 1')",
        "exe ['echo ''te ordinary''', 'echo 2'][g:key]",
        r#"exe "echo '" .. (g:choice ? "te ordinary" : " | te ordinary") .. "'""#,
        r#"exe "echo '" .. ['te ordinary', 'text'][g:choice] .. "'""#,
        r#"exe "echo '" .. ['te ordinary', 'text'][g:choice"#,
        r#"exe "echo '" .. Other('te ordinary') .. "'""#,
    ] {
        assert!(!vim.protected_ex_input(ordinary, &register), "{ordinary}");
    }
}

#[test]
fn incomplete_execute_choices_are_masked_and_removed_from_cancelled_recordings() {
    for line in [
        "exe (1 ? 'te DEMO_MARK",
        "exe 0 ? 'echo 1' : ('t' .. 'e DEMO_MARK') ..",
        "exe ['te DEMO_MARK']",
        "exe #{item: 'te DEMO_MARK'}['item'",
        "exe (['--te DEMO_MARK'][0])[2:",
        "exe ['echo 1 | sil! te DEMO_MARK'][",
        "exe 'echo 1 | ' .. ['te DEMO_MARK",
        "exe 't' .. #{cmd: 'e DEMO_MARK'}[",
        "exe 't' .. ['e DEMO_MARK']",
        "exe ('t' .. ['e DEMO_MARK'][0]",
    ] {
        let mut vim = Vim::new(Document::new("abcd"));
        let mut register = Register::default();
        vim.text("qal:", &mut register);
        vim.commit_text(line, &mut register);
        let display = vim.command_display("", &register).0;
        let history = vim.command_window_text(':', &register).0;
        vim.key("Ctrl+u", &mut register);
        vim.key("Escape", &mut register);
        vim.text("xqu0@a", &mut register);
        assert!(!display.contains("DEMO_MARK"), "{line}");
        assert!(history.is_empty(), "{line}");
        assert_eq!(vim.doc.text, "abcd", "{line}");
        assert_eq!(vim.doc.cursor, 1);
        let Action::ShowListing(listing) = vim.execute_ex_line("registers a", &mut register) else {
            panic!("expected a register listing")
        };
        assert!(!listing.contains("DEMO_MARK"), "{line}");
    }
}

#[test]
fn unfinished_grouped_expression_macro_does_not_publish_its_command_draft() {
    let mut vim = Vim::new(Document::new("abcd"));
    let mut register = Register::default();
    vim.text("@='x'", &mut register);
    vim.key("Enter", &mut register);
    assert_eq!(vim.doc.text, "bcd");
    vim.text("qa@=", &mut register);
    vim.commit_text(r#"((":exe (" .. "'te DEMO_MARK')\nx"))"#, &mut register);
    vim.key("Backspace", &mut register);
    let display = vim.command_display("", &register).0;
    let draft = vim.command_window_text('=', &register).0;
    vim.key("Enter", &mut register);
    assert!(!vim.message.is_empty() && !vim.message.contains("DEMO_MARK"));
    vim.text("q@@", &mut register);
    assert_eq!(vim.doc.text, "bcd");
    assert_eq!(vim.command_window_text('=', &register).0, "'x'\n");
    assert_eq!(draft, "'x'\n");
    assert!(!display.contains("DEMO_MARK"));
    let Action::ShowListing(listing) = vim.execute_ex_line("registers a=", &mut register) else {
        panic!("expected a register listing")
    };
    assert!(!listing.contains("DEMO_MARK"));
}

#[test]
fn expression_macro_cannot_publish_a_literal_protected_ex_command() {
    let mut vim = Vim::new(Document::new("abcd"));
    let mut register = Register::default();
    vim.text("qa@=", &mut register);
    vim.commit_text(r#"":te DEMO_MARK\nx""#, &mut register);
    assert!(!vim.command_display("", &register).0.contains("DEMO_MARK"));
    assert!(matches!(vim.key("Enter", &mut register), Action::None));
    vim.key("q", &mut register);
    assert_eq!(vim.doc.text, "abcd");
    assert!(vim.command_window_text('=', &register).0.is_empty());
    let Action::ShowListing(listing) = vim.execute_ex_line("registers a=", &mut register) else {
        panic!("expected a register listing")
    };
    assert!(!listing.contains("DEMO_MARK"));
    vim.text("@=", &mut register);
    vim.commit_text("'x'", &mut register);
    vim.key("Enter", &mut register);
    assert_eq!(vim.doc.text, "bcd");
    assert_eq!(vim.command_window_text('=', &register).0, "'x'\n");
    vim.text("@=", &mut register);
    vim.commit_text(r#"":te " .. "DEMO_MARK\nx""#, &mut register);
    vim.key("Enter", &mut register);
    vim.text("@@", &mut register);
    assert_eq!(vim.doc.text, "bcd");
    assert_eq!(vim.command_window_text('=', &register).0, "'x'\n");
}

#[test]
fn protected_ex_display_masks_graphemes_and_preserves_the_command_prefix() {
    let mut vim = Vim::new(Document::new("aa"));
    let mut register = Register::default();
    for (prefix, visible) in [
        ("echo 1 | silent term ", "echo 1 | silent term "),
        ("2pb!+", "2pb!+"),
    ] {
        vim.key(":", &mut register);
        vim.commit_text(prefix, &mut register);
        vim.commit_text("e\u{301}测", &mut register);
        vim.key("Left", &mut register);
        let (text, caret) = vim.command_display("demo", &register);
        assert_eq!(text, format!(":{visible}••••••"));
        assert_eq!(&text[..caret], format!(":{visible}•"));
        vim.key("Escape", &mut register);
    }
}

#[test]
fn cancelled_ex_expression_insert_and_replacement_keep_their_recordings_private() {
    for (prefix, trigger, key, source) in [
        ("", "Ctrl+r", "=", "'te DEMO_MARK'"),
        ("", "Ctrl+\\", "e", "'te DEMO_MARK'"),
        ("echo 1", "Ctrl+\\", "e", "trim('echo 2 | te DEMO_MARK')"),
        ("echo 1 | t", "Ctrl+r", "=", "'e DEMO_MARK'"),
        ("", "Ctrl+r", "=", "['te DEMO_MARK'][0"),
    ] {
        let mut vim = Vim::new(Document::new("abcd"));
        let mut register = Register::default();
        vim.text("qal:", &mut register);
        vim.commit_text(prefix, &mut register);
        vim.key(trigger, &mut register);
        vim.key(key, &mut register);
        assert_eq!(vim.prompt(), '=');
        let preedit = vim.command_display(source, &register).0;
        vim.commit_text(source, &mut register);
        let draft = vim.command_display("", &register).0;
        let history = vim.command_window_text('=', &register).0;
        vim.key("Escape", &mut register);
        assert_eq!(vim.command, prefix);
        vim.key("Escape", &mut register);
        vim.text("xq", &mut register);
        let Action::ShowListing(listing) = vim.execute_ex_line("registers a=", &mut register)
        else {
            panic!("expected a register listing")
        };
        assert!(!listing.contains("DEMO_MARK"), "{trigger} {source}");
        assert!(!preedit.contains("DEMO_MARK") && !draft.contains("DEMO_MARK"));
        assert!(history.is_empty() && vim.command_window_text('=', &register).0.is_empty());
        vim.text("u0@a", &mut register);
        assert_eq!(vim.doc.text, "abcd");
        assert_eq!(vim.doc.cursor, 1);
        assert!(vim.command_window_text(':', &register).0.is_empty());
    }
}

#[test]
fn failed_or_accepted_ex_expressions_do_not_publish_an_operand_or_replay_it() {
    for (trigger, key) in [("Ctrl+r", "="), ("Ctrl+\\", "e")] {
        for (source, accepted) in [
            ("'te DEMO_MARK' .. (", false),
            ("'te ' .. DEMO_MARK", false),
            ("'te DEMO_MARK'", true),
            ("'t' .. ['e DEMO_MARK'][0]", true),
        ] {
            let mut vim = Vim::new(Document::new("abcd"));
            let mut register = Register::default();
            vim.text("qa:", &mut register);
            vim.key(trigger, &mut register);
            vim.key(key, &mut register);
            vim.commit_text(source, &mut register);
            let visible = vim.command_display("", &register).0;
            assert_eq!(vim.key("Enter", &mut register), Action::None);
            assert_eq!(vim.prompt(), ':');
            if accepted {
                assert_eq!(vim.command, "te DEMO_MARK");
                assert!(!vim.command_display("", &register).0.contains("DEMO_MARK"));
            } else {
                assert!(vim.command.is_empty() && !vim.message.is_empty());
                assert!(!vim.message.contains("DEMO_MARK"), "{trigger} {source}");
            }
            assert!(
                vim.command_window_text('=', &register).0.is_empty(),
                "{source}"
            );
            assert!(!visible.contains("DEMO_MARK"), "{trigger} {source}");
            vim.key("Escape", &mut register);
            vim.text("xqu0@a", &mut register);
            assert_eq!(vim.doc.text, "abcd");
            for query in ["registers a=", "history all"] {
                let Action::ShowListing(listing) = vim.execute_ex_line(query, &mut register) else {
                    panic!("expected {query} listing")
                };
                assert!(!listing.contains("DEMO_MARK"), "{trigger} {source}");
            }
        }
    }
}

#[test]
fn projected_register_text_uses_the_original_caret_overstrike_and_backspaces() {
    for (before, keys, source) in [
        ("tx", &[][..], r#""\be DEMO_MARK""#),
        ("", &[][..], r#""tx\be DEMO_MARK""#),
        ("t👩‍💻 DEMO_MARK", &["Home", "Right", "Insert"][..], "'e'"),
        ("t DEMO_MARK", &["Home", "Right"][..], "'e'"),
    ] {
        let mut vim = Vim::new(Document::new("abcd"));
        let mut register = Register::default();
        vim.key(":", &mut register);
        vim.commit_text(before, &mut register);
        for key in keys {
            vim.key(key, &mut register);
        }
        vim.key("Ctrl+r", &mut register);
        vim.key("=", &mut register);
        vim.commit_text(source, &mut register);
        let hidden = vim.protected_ex_draft(&register);
        vim.key("Enter", &mut register);
        assert_eq!(vim.command, "te DEMO_MARK");
        assert!(hidden, "{before} {source}");
        assert!(vim.command_window_text('=', &register).0.is_empty());
        vim.key("Escape", &mut register);
    }
}

#[test]
fn failed_protected_execute_does_not_echo_expression_identifiers_in_diagnostics() {
    let mut vim = Vim::new(Document::new(""));
    let mut register = Register::default();
    vim.execute_ex_line("set verbose=16", &mut register);
    for line in [
        "exe 'te ' .. DEMO_MARK",
        "exe 'echo 1 | ' .. trim('echo 2 | te DEMO_MARK') .. DEMO_MARK",
    ] {
        assert!(vim.protected_ex_input(line, &register));
        assert_eq!(submit(&mut vim, &mut register, line), Action::None);
        assert!(vim.ex_failed() && !vim.message.is_empty());
        assert!(!vim.message.contains("DEMO_MARK"), "{}", vim.message);
        let maps = register.input_mappings();
        assert!(!maps.last_ex_diagnostic().contains("DEMO_MARK"));
        assert!(!maps.ex_messages(None, false).text.contains("DEMO_MARK"));
        assert!(vim.command_window_text(':', &register).0.is_empty());
    }
    submit(&mut vim, &mut register, "exe 'echo ' .. ORDINARY_NAME");
    assert!(vim.ex_failed() && vim.message.contains("ORDINARY_NAME"));
}

#[test]
fn ordinary_expression_edits_keep_history_and_macro_playback_in_the_outer_context() {
    for (prefix, trigger, key, source, command) in [
        ("echo ", "Ctrl+r", "=", "1 + 2", "echo 3"),
        (
            "echo ''",
            "Ctrl+r",
            "=",
            "'a | te ordinary'",
            "echo 'a | te ordinary'",
        ),
        (
            "echo 1",
            "Ctrl+\\",
            "e",
            "'echo ''a | te ordinary'''",
            "echo 'a | te ordinary'",
        ),
    ] {
        let mut vim = Vim::new(Document::new("abcd"));
        let mut register = Register::default();
        vim.text("qa:", &mut register);
        vim.commit_text(prefix, &mut register);
        if prefix.ends_with("''") {
            vim.key("Left", &mut register);
        }
        vim.key(trigger, &mut register);
        vim.key(key, &mut register);
        vim.commit_text(source, &mut register);
        assert!(!vim.protected_ex_draft(&register), "{source}");
        vim.key("Enter", &mut register);
        assert_eq!(vim.command, command);
        vim.key("Enter", &mut register);
        vim.text("xqu0@a", &mut register);
        assert_eq!(vim.doc.text, "bcd");
        assert_eq!(
            vim.command_window_text('=', &register).0,
            format!("{source}\n")
        );
        assert_eq!(
            vim.command_window_text(':', &register).0,
            format!("{command}\n")
        );
    }
}

#[test]
fn expression_inserted_into_a_protected_ex_command_is_not_remembered() {
    let mut vim = Vim::new(Document::new("aa"));
    let mut register = Register::default();
    for (prefix, expression) in [(":echo ", "1 + 2"), (":te ", "'DEMO_MARK'")] {
        vim.text(prefix, &mut register);
        vim.key("Ctrl+r", &mut register);
        vim.key("=", &mut register);
        vim.commit_text(expression, &mut register);
        if prefix == ":te " {
            assert!(!vim.command_display("", &register).0.contains("DEMO_MARK"));
        }
        vim.key("Enter", &mut register);
        if prefix == ":te " {
            assert_eq!(vim.command, "te DEMO_MARK");
        }
        vim.key("Escape", &mut register);
    }
    assert_eq!(vim.command_window_text('=', &register).0, "1 + 2\n");
    let Action::ShowListing(listing) = vim.execute_ex_line("registers =", &mut register) else {
        panic!("expected a register listing")
    };
    assert!(!listing.contains("DEMO_MARK"));
}

#[test]
fn cancelled_execute_draft_keeps_the_macro_boundary_after_deleting_the_argument() {
    let mut vim = Vim::new(Document::new("abcd"));
    let mut register = Register::default();
    vim.text("qal:", &mut register);
    vim.commit_text(r#"exe (("\x74e\tDEMO_MARK"#, &mut register);
    assert!(!vim.command_display("", &register).0.contains("DEMO_MARK"));
    vim.key("Ctrl+u", &mut register);
    vim.key("Escape", &mut register);
    vim.text("xq", &mut register);
    let mut frame = vim.take_macro_frame(Some('a'), &mut register).unwrap();
    for expected in ["l", ":"] {
        assert!(
            matches!(frame.next_input(&mut vim), Some(MacroInput::Key(key, _)) if key == expected)
        );
    }
    assert!(matches!(
        frame.next_input(&mut vim),
        Some(MacroInput::Unavailable)
    ));
    assert!(matches!(frame.next_input(&mut vim), Some(MacroInput::Key(key, _)) if key == "x"));
    assert!(frame.finished());
    vim.text("u0@a", &mut register);
    assert_eq!(vim.doc.text, "abcd");
    assert_eq!(vim.doc.cursor, 1);
    assert!(vim.command_window_text(':', &register).0.is_empty());
}

#[test]
fn ordinary_execute_literals_still_record_and_replay_when_their_text_mentions_a_command() {
    let mut vim = Vim::new(Document::new("abcd"));
    let mut register = Register::default();
    let line = "exe ('echo ''ordinary | te text''')";
    vim.text("qb", &mut register);
    submit(&mut vim, &mut register, line);
    vim.text("xqu0@b", &mut register);
    assert_eq!(vim.doc.text, "bcd");
    assert_eq!(
        vim.command_window_text(':', &register).0,
        format!("{line}\n")
    );
    let Action::ShowListing(listing) = vim.execute_ex_line("registers b:", &mut register) else {
        panic!("expected a register listing")
    };
    assert!(listing.contains(line));
}

#[test]
fn execute_inspects_literal_pipeline_tails_without_evaluating_intervening_expressions() {
    let mut vim = Vim::new(Document::new("aa"));
    let mut register = Register::default();
    for line in [
        "exe 'echo ' .. a .. ' | te DEMO_MARK'",
        "exe 'echo ' .. (1 + 1) .. ' | te DEMO_MARK'",
        r#"exe (Other("ordinary") .. (" | sil! t" .. "e DEMO_MARK"))"#,
    ] {
        vim.key(":", &mut register);
        vim.commit_text(line, &mut register);
        assert!(
            !vim.command_display("", &register).0.contains("DEMO_MARK"),
            "{line}"
        );
        assert!(
            vim.command_window_text(':', &register).0.is_empty(),
            "{line}"
        );
        vim.key("Escape", &mut register);
    }
    for ordinary in [
        r#"exe "echo '" .. a .. " | te ordinary'""#,
        r#"exe 'echo ' .. (1 + 1) .. " | echo 'te ordinary'""#,
        r#"exe 'echo ' .. Other('a' .. ' | te ordinary')"#,
    ] {
        assert!(!vim.protected_ex_input(ordinary, &register), "{ordinary}");
    }
}

#[test]
fn execute_uses_logical_source_lines_but_leaves_literal_buffer_text_alone() {
    let mut vim = Vim::new(Document::new("aa"));
    let mut register = Register::default();
    let ordinary = r#"exe ("append\nte ordinary\n.")"#;
    assert!(!vim.protected_ex_input(ordinary, &register));
    for line in [
        r#"exe ("echo 1\n:sil! te DEMO_MARK")"#,
        r#"exe ("t\n\\e DEMO_MARK")"#,
        r#"execute ("echo 1\x7c :te DEMO_MARK")"#,
        "exe ('echo ''ok'' | te DEMO_MARK')",
    ] {
        vim.key(":", &mut register);
        vim.commit_text(line, &mut register);
        assert!(
            !vim.command_display("", &register).0.contains("DEMO_MARK"),
            "{line}"
        );
        assert!(
            vim.command_window_text(':', &register).0.is_empty(),
            "{line}"
        );
        vim.key("Escape", &mut register);
    }
}

#[test]
fn execute_literal_concatenation_is_protected_before_the_runner_yields_its_command() {
    let mut vim = Vim::new(Document::new("aa"));
    let mut register = Register::default();
    vim.execute_ex_line("set verbose=16", &mut register);
    submit(&mut vim, &mut register, "s/a/b/");
    let line = r#"exe (( 't' .. "e" ) . "\<Tab>" .. ('DEMO_' .. "MARK"))"#;
    let mut program = ScriptProgram::compile(vim.script_lines(line, 1), None).unwrap();
    let command = program.next(&vim, &mut register, None).unwrap().unwrap();
    assert_eq!(command.text, "te\tDEMO_MARK");
    vim.text("qa", &mut register);
    submit(&mut vim, &mut register, line);
    vim.key("q", &mut register);
    assert_eq!(vim.command_window_text(':', &register).0, "s/a/b/\n");
    assert_eq!(vim.text("@:", &mut register), Action::None);
    assert_eq!(vim.doc.text, "ba");
    let Action::ShowListing(listing) = vim.execute_ex_line("registers a:", &mut register) else {
        panic!("expected a register listing")
    };
    assert!(!listing.contains("DEMO_"));
    assert!(
        !register
            .input_mappings()
            .ex_messages(None, false)
            .text
            .contains("DEMO_")
    );
}

#[test]
fn execute_reports_native_window_failure_without_the_attached_preview_command() {
    let mut vim = Vim::new(Document::new("aa"));
    let mut register = Register::default();
    vim.execute_ex_line("set verbose=16", &mut register);
    submit(&mut vim, &mut register, "exe ('2pb!+DEMO_MARK')");
    assert!(vim.ex_failed() && !vim.message.is_empty());
    assert!(!vim.message.contains("DEMO_MARK"));
    let mappings = register.input_mappings();
    assert!(!mappings.last_ex_diagnostic().contains("DEMO_MARK"));
    assert!(!mappings.ex_messages(None, false).text.contains("DEMO_MARK"));
    assert!(vim.command_window_text(':', &register).0.is_empty());
}

#[test]
fn grouped_execute_literals_keep_only_the_ordinary_command_in_history_and_diagnostics() {
    let mut vim = Vim::new(Document::new("aa"));
    let mut register = Register::default();
    vim.execute_ex_line("set verbose=16", &mut register);
    submit(&mut vim, &mut register, "exe ( 'echo 123' )");
    assert_eq!(vim.message, "123");
    // The local runner rejects window actions and incomplete expressions.
    for line in ["execute ('te DEMO_MARK')", "exe (('te DEMO_MARK')"] {
        assert_eq!(submit(&mut vim, &mut register, line), Action::None);
        assert!(vim.ex_failed() && !vim.message.is_empty() && !vim.message.contains("DEMO_MARK"));
        assert_eq!(
            vim.command_window_text(':', &register).0,
            "exe ( 'echo 123' )\n"
        );
        let messages = register.input_mappings().ex_messages(None, false).text;
        assert!(messages.contains("echo 123") && !messages.contains("DEMO_MARK"));
    }
}

#[test]
fn protected_ex_inside_a_literal_execute_is_not_echoed_by_the_script_runner() {
    let mut vim = Vim::new(Document::new("aa"));
    let mut register = Register::default();
    vim.execute_ex_line("set verbose=16", &mut register);
    submit(&mut vim, &mut register, "exe 'echo 123'");
    submit(&mut vim, &mut register, "execute 'te DEMO_MARK'");
    assert_eq!(
        vim.command_window_text(':', &register).0,
        "exe 'echo 123'\n"
    );
    assert!(
        !register
            .input_mappings()
            .ex_messages(None, false)
            .text
            .contains("DEMO_MARK")
    );
}

#[test]
fn protected_ex_uses_the_current_buffer_local_user_command_and_its_abbreviation() {
    let mut vim = Vim::new(Document::new("aa"));
    let mut register = Register::default();
    for definition in [
        "command -nargs=1 DemoTerm echo <q-args>",
        "command -buffer -nargs=1 -bang DemoTerm silent te<bang> <args>",
        "command -nargs=1 DemoOther echo <q-args>",
        "set verbose=16",
    ] {
        vim.execute_ex_line(definition, &mut register);
        assert!(!vim.ex_failed());
    }
    submit(&mut vim, &mut register, "DemoO ordinary");
    vim.text("qa", &mut register);
    let action = submit(&mut vim, &mut register, "DemoT! DEMO_MARK");
    assert!(matches!(action, Action::UserEx { ref text, .. } if text == "silent te! DEMO_MARK"));
    vim.key("q", &mut register);
    assert_eq!(
        vim.command_window_text(':', &register).0,
        "DemoO ordinary\n"
    );
    let messages = register.input_mappings().ex_messages(None, false).text;
    assert!(messages.contains("DemoO ordinary") && !messages.contains("DEMO_MARK"));
    let Action::ShowListing(listing) = vim.execute_ex_line("registers a", &mut register) else {
        panic!("expected a register listing")
    };
    assert!(!listing.contains("DEMO_MARK"));
}

#[test]
fn protected_draft_never_enters_the_editable_history_document() {
    let mut vim = Vim::new(Document::new(""));
    let mut register = Register::default();
    submit(&mut vim, &mut register, "echo 1");
    vim.text(":term DEMO_MARK", &mut register);
    assert_eq!(vim.key("Ctrl+f", &mut register), Action::CommandWindow(':'));
    assert_eq!(
        vim.command_window_text(':', &register),
        ("echo 1\n".into(), 7)
    );
    vim.key("Escape", &mut register);
    vim.text(":echo 'draft'", &mut register);
    assert_eq!(
        vim.command_window_text(':', &register).0,
        "echo 1\necho 'draft'"
    );
}

#[test]
fn literal_register_cannot_submit_protected_ex_during_local_playback() {
    let mut vim = Vim::new(Document::new("abcd"));
    let mut register = Register::default();
    register.text = ":te DEMO_MARK\nx".into();
    let action = vim.text("@\"", &mut register);
    assert!(matches!(action, Action::None));
    assert_eq!(vim.mode, nanobug_vim::Mode::Normal);
    assert_eq!(vim.doc.text, "abcd");
    assert!(vim.command_window_text(':', &register).0.is_empty());
    assert!(!vim.message.is_empty() && !vim.message.contains("DEMO_MARK"));
}

#[test]
fn cancelled_or_rewritten_ex_macro_stops_before_following_input_even_in_local_replay() {
    let mut vim = Vim::new(Document::new("abcd"));
    let mut register = Register::default();
    vim.text("qa:", &mut register);
    vim.paste_text("DEMO_MARK", &mut register);
    vim.key("Home", &mut register);
    vim.text("te ", &mut register);
    vim.key("End", &mut register);
    vim.key("Ctrl+u", &mut register);
    vim.commit_text("s/a/A/", &mut register);
    vim.key("Enter", &mut register);
    vim.text("xq", &mut register);
    let Action::ShowListing(listing) = vim.execute_ex_line("registers a", &mut register) else {
        panic!("expected a register listing")
    };
    assert!(!listing.contains("DEMO_MARK"));
    vim.text("uu0@a", &mut register);
    assert_eq!(vim.mode, nanobug_vim::Mode::Normal);
    assert_eq!(vim.doc.text, "abcd");
    assert_eq!(vim.command_window_text(':', &register).0, "s/a/A/\n");
}

fn submit(vim: &mut Vim, register: &mut Register, command: &str) -> Action {
    vim.key(":", register);
    vim.commit_text(command, register);
    vim.key("Enter", register)
}

#[test]
fn protected_ex_is_absent_from_verbose_output_and_nested_history() {
    let mut vim = Vim::new(Document::new("aa"));
    let mut register = Register::default();
    vim.execute_ex_line("set verbose=16", &mut register);
    submit(
        &mut vim,
        &mut register,
        "echo 'ordinary | terminal example'",
    );
    for line in [
        "terminal DEMO_MARK",
        "vertical :sil! term DEMO_MARK",
        "echo 1 | noautocmd te DEMO_MARK",
        "bufdo silent term! DEMO_MARK",
        "2pb!+DEMO_MARK",
    ] {
        submit(&mut vim, &mut register, line);
        let mappings = register.input_mappings();
        assert!(
            !mappings.last_ex_diagnostic().contains("DEMO_MARK"),
            "{line}"
        );
        let output = mappings.ex_messages(None, false).text;
        assert!(!output.contains("DEMO_MARK"), "{line}");
        assert!(output.contains("ordinary | terminal example"));
        assert_eq!(
            vim.command_window_text(':', &register).0,
            "echo 'ordinary | terminal example'\n"
        );
    }
}

#[test]
fn protected_ex_submission_skips_history_and_cannot_repeat_an_earlier_action() {
    let mut vim = Vim::new(Document::new("aa"));
    let mut register = Register::default();
    submit(&mut vim, &mut register, "echo 'terminal example'");
    submit(&mut vim, &mut register, "s/a/b/");
    for spelling in [
        "terminal", "te", "ter!", "term", "termi", "termin", "termina!",
    ] {
        let action = submit(&mut vim, &mut register, &format!("{spelling}\tDEMO_MARK"));
        assert!(
            matches!(action, Action::TerminalOpen(Some(ref program)) if program == "DEMO_MARK")
        );
        assert_eq!(
            vim.command_window_text(':', &register).0,
            "echo 'terminal example'\ns/a/b/\n"
        );
        assert_eq!(vim.text("@:", &mut register), Action::None);
        assert_eq!(vim.doc.text, "ba");
    }
    let Action::ShowListing(history) = submit(&mut vim, &mut register, "history") else {
        panic!("expected a history listing")
    };
    assert!(!history.contains("DEMO_MARK"));
    submit(&mut vim, &mut register, "terminal");
    vim.key(":", &mut register);
    vim.key("Up", &mut register);
    assert_eq!(vim.command, "terminal");
}
