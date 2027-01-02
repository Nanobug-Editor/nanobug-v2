//! Default assignments for grammar slots. Suffixes are resolved in their own
//! context, so rebinding an operator, prefix or motion never rebuilds a product.
use nanobug::shortcuts::bindings::{Binding, Layer};

fn bind(bindings: &mut Vec<Binding>, condition: &str, entries: &[(&str, &str)]) {
    let condition = format!("vim.enabled && ({condition})");
    for &(aliases, id) in entries {
        for (index, key) in aliases.split_ascii_whitespace().enumerate() {
            let mut binding = Binding::new(Layer::Profile, key, id)
                .expect("valid Vim default")
                .focus("editor")
                .when(&condition)
                .expect("Vim grammar condition");
            binding.primary = index == 0;
            bindings.push(binding);
        }
    }
}

pub(in crate::grid::workspace) fn default_bindings(bindings: &mut Vec<Binding>) {
    for (offset, &key) in nanobug::vim::SPELL_SUGGESTION_KEYS.iter().enumerate() {
        let mut binding = Binding::new(
            Layer::Profile,
            &char::from(key).to_string(),
            "vim.spell.choose",
        )
        .expect("spelling candidate")
        .focus("editor")
        .when(r#"vim.enabled && vim.position == "spelling""#)
        .expect("spelling picker");
        binding.args = serde_json::json!({"index":offset + 1});
        bindings.push(binding);
    }
    // In a plugin-painted document the guest owns other unclaimed primary keys.
    bind(
        bindings,
        "host.file_view",
        &[(":", "vim.open_ex"), ("Escape", "vim.leave_mode")],
    );
    bind(
        bindings,
        "host.script_sleep",
        &[("Escape", "execution.cancel")],
    );
    bind(
        bindings,
        "text && !vim.pending",
        &[("Ctrl+Shift+v Meta+v", "text.paste")],
    );
    bind(
        bindings,
        r#"text && mode != "insert" && mode != "replace" && !vim.pending"#,
        &[("Ctrl+v", "text.paste")],
    );
    bind(
        bindings,
        r#"vim.position == "insert_control""#,
        &[
            ("u", "vim.insert.undo_break"),
            ("U", "vim.insert.undo_keep"),
            ("j Ctrl+j Down", "vim.insert.next_row_start"),
            ("k Ctrl+k Up", "vim.insert.previous_row_start"),
        ],
    );
    bind(
        bindings,
        r#"vim.position == "completion""#,
        &[
            ("Ctrl+o Ctrl+u", "vim.complete.plugin"),
            ("Ctrl+f", "vim.complete.files"),
            ("Ctrl+l", "vim.complete.lines"),
            ("Ctrl+n", "vim.complete.next_word"),
            ("Ctrl+p", "vim.complete.previous_word"),
            ("Ctrl+i Tab", "vim.complete.identifier"),
            ("Ctrl+d", "vim.complete.definition"),
            ("Ctrl+k", "vim.complete.dictionary"),
            ("Ctrl+t", "vim.complete.thesaurus"),
            ("Ctrl+r", "vim.complete.register"),
            ("Ctrl+v Ctrl+q", "vim.complete.ex"),
            ("Ctrl+s s", "vim.complete.spelling"),
            ("Ctrl+z", "vim.complete.cancel"),
            ("Ctrl+e", "vim.complete.scroll_down"),
            ("Ctrl+y", "vim.complete.scroll_up"),
        ],
    );
    bind(
        bindings,
        r#"vim.position == "select""#,
        &[
            ("Ctrl+o", "vim.select.once"),
            ("Ctrl+g", "vim.select.visual"),
            ("Delete Backspace", "vim.select.delete"),
            ("Left", "vim.select.left"),
            ("Right", "vim.select.right"),
            ("Up", "vim.select.up"),
            ("Down", "vim.select.down"),
            ("Home", "vim.select.start"),
            ("End", "vim.select.end"),
        ],
    );
    bind(
        bindings,
        r#"vim.position == "g" && vim.operator == """#,
        &[
            ("O", "vim.outline"),
            ("J", "vim.join_without_space"),
            ("I", "vim.insert_line_start"),
            ("i", "vim.insert_last"),
            ("r", "vim.virtual_replace_char"),
            ("R", "vim.virtual_replace"),
            ("p", "vim.put_and_advance"),
            ("P", "vim.put_before_and_advance"),
            ("*", "vim.search_partial"),
            ("#", "vim.search_partial_back"),
            ("&", "vim.substitute_all"),
            ("+", "vim.history.newer"),
            ("-", "vim.history.older"),
            (",", "vim.change.next"),
            (";", "vim.change.previous"),
            ("v", "vim.reselect"),
            ("V", "vim.keep_visual_exit"),
            ("h", "vim.select.character"),
            ("H", "vim.select.line"),
            ("Ctrl+h Backspace", "vim.select.block"),
            ("Q", "vim.ex_mode"),
            ("a", "vim.character_info"),
            ("8", "vim.utf8_info"),
            ("<", "vim.previous_message"),
            ("s", "vim.sleep"),
            ("Ctrl+g", "vim.file_statistics"),
            ("f", "vim.open_path"),
            ("F", "vim.open_path_line"),
            ("x", "vim.open_external"),
            ("t", "vim.tab.next"),
            ("T", "vim.tab.previous"),
            ("Tab Ctrl+i", "vim.tab.recent"),
            ("=", "vim.help_code"),
        ],
    );
    bind(
        bindings,
        r#"vim.position == "g" && mode != "normal" && vim.operator == """#,
        &[
            ("Ctrl+a", "vim.selection.increment_sequence"),
            ("Ctrl+x", "vim.selection.decrement_sequence"),
        ],
    );
    bind(
        bindings,
        r#"vim.position == "z" && vim.operator == """#,
        &[
            ("a", "vim.fold.toggle"),
            ("A", "vim.fold.toggle_recursive"),
            ("c", "vim.fold.close"),
            ("C", "vim.fold.close_recursive"),
            ("o", "vim.fold.open"),
            ("O", "vim.fold.open_recursive"),
            ("d", "vim.fold.delete"),
            ("D", "vim.fold.delete_recursive"),
            ("E", "vim.fold.delete_all"),
            ("F", "vim.fold.create_lines"),
            ("i", "vim.fold.toggle_enabled"),
            ("n", "vim.fold.disable"),
            ("N", "vim.fold.enable"),
            ("m", "vim.fold.close_level"),
            ("M", "vim.fold.close_all"),
            ("r", "vim.fold.open_level"),
            ("R", "vim.fold.open_all"),
            ("v", "vim.fold.reveal"),
            ("x", "vim.fold.reset_reveal"),
            ("X", "vim.fold.reset"),
            ("z", "vim.scroll.center"),
            ("t", "vim.scroll.top"),
            ("b", "vim.scroll.bottom"),
            ("Enter Ctrl+m Ctrl+j", "vim.scroll.top_nonblank"),
            (".", "vim.scroll.center_nonblank"),
            ("-", "vim.scroll.bottom_nonblank"),
            ("+", "vim.scroll.forward"),
            ("^", "vim.scroll.back"),
            ("h Left", "vim.scroll.left"),
            ("l Right", "vim.scroll.right"),
            ("H", "vim.scroll.left_half"),
            ("L", "vim.scroll.right_half"),
            ("s", "vim.scroll.column_start"),
            ("e", "vim.scroll.column_end"),
            ("g", "vim.spell.good"),
            ("G", "vim.spell.good_session"),
            ("w", "vim.spell.bad"),
            ("W", "vim.spell.bad_session"),
            ("u", "vim.spell.undo"),
            ("=", "vim.spell.suggestions"),
            ("p", "vim.put_block"),
            ("P", "vim.put_block_before"),
        ],
    );
    bind(
        bindings,
        r#"vim.position == "[" && vim.operator == """#,
        &[
            ("f", "vim.bracket.previous_file"),
            ("i", "vim.bracket.previous_identifier"),
            ("I", "vim.bracket.previous_identifiers"),
            ("Ctrl+i Tab", "vim.bracket.previous_identifier_jump"),
            ("Ctrl+d", "vim.bracket.previous_definition"),
            ("p P", "vim.bracket.previous_put"),
            ("Space", "vim.bracket.previous_line"),
            ("b", "vim.bracket.previous_buffer"),
            ("B", "vim.bracket.first_buffer"),
            ("a", "vim.bracket.previous_argument"),
            ("A", "vim.bracket.first_argument"),
            ("d", "vim.bracket.previous_diagnostic"),
            ("D", "vim.bracket.first_diagnostic"),
            ("q", "vim.bracket.previous_quickfix"),
            ("Q", "vim.bracket.first_quickfix"),
            ("l", "vim.bracket.previous_location"),
            ("L", "vim.bracket.first_location"),
            ("e", "vim.bracket.previous_error"),
            ("w", "vim.bracket.previous_warning"),
            ("Ctrl+q", "vim.bracket.previous_quickfix_file"),
            ("Ctrl+l", "vim.bracket.previous_location_file"),
        ],
    );
    bind(
        bindings,
        r#"vim.position == "[" && mode != "normal" && vim.operator == """#,
        &[("n", "vim.selection.syntax_previous")],
    );
    bind(
        bindings,
        r#"vim.position == "]" && vim.operator == """#,
        &[
            ("f", "vim.bracket.next_file"),
            ("i", "vim.bracket.next_identifier"),
            ("I", "vim.bracket.next_identifiers"),
            ("Ctrl+i Tab", "vim.bracket.next_identifier_jump"),
            ("Ctrl+d", "vim.bracket.next_definition"),
            ("p", "vim.bracket.next_put"),
            ("P", "vim.bracket.next_put_before"),
            ("Space", "vim.bracket.next_line"),
            ("b", "vim.bracket.next_buffer"),
            ("B", "vim.bracket.last_buffer"),
            ("a", "vim.bracket.next_argument"),
            ("A", "vim.bracket.last_argument"),
            ("d", "vim.bracket.next_diagnostic"),
            ("D", "vim.bracket.last_diagnostic"),
            ("q", "vim.bracket.next_quickfix"),
            ("Q", "vim.bracket.last_quickfix"),
            ("l", "vim.bracket.next_location"),
            ("L", "vim.bracket.last_location"),
            ("e", "vim.bracket.next_error"),
            ("w", "vim.bracket.next_warning"),
            ("Ctrl+q", "vim.bracket.next_quickfix_file"),
            ("Ctrl+l", "vim.bracket.next_location_file"),
        ],
    );
    bind(
        bindings,
        r#"vim.position == "]" && mode != "normal" && vim.operator == """#,
        &[("n", "vim.selection.syntax_next")],
    );
    bind(
        bindings,
        r#"vim.position == "Z""#,
        &[("Z", "vim.leave_and_save"), ("Q", "vim.discard_and_close")],
    );
    bind(
        bindings,
        r#"vim.position == "command""#,
        &[
            ("Ctrl+y", "vim.scroll.up"),
            ("Ctrl+e", "vim.scroll.down"),
            ("Ctrl+u", "vim.scroll.half_up"),
            ("Ctrl+d", "vim.scroll.half_down"),
            ("PageUp Shift+Up Ctrl+b", "vim.scroll.page_up"),
            (
                "PageDown Shift+Down Shift+Enter Ctrl+f",
                "vim.scroll.page_down",
            ),
        ],
    );
    bind(
        bindings,
        r#"vim.position == "input" && (mode == "insert" || mode == "replace")"#,
        &[
            ("PageUp", "vim.scroll.page_up"),
            ("PageDown", "vim.scroll.page_down"),
        ],
    );
    bind(
        bindings,
        r#"vim.position == "input" && (mode == "insert" || mode == "replace")"#,
        &[
            ("Enter Ctrl+j Ctrl+m", "vim.insert.newline"),
            ("Tab Ctrl+i", "vim.insert.tab"),
            ("Backspace Ctrl+h", "vim.insert.backspace"),
            ("Delete", "vim.insert.delete"),
            ("Ctrl+w", "vim.insert.delete_word"),
            ("Ctrl+u", "vim.insert.delete_start"),
            ("Ctrl+t", "vim.insert.indent"),
            ("Ctrl+d", "vim.insert.outdent"),
            ("Ctrl+e", "vim.insert.copy_below"),
            ("Ctrl+y", "vim.insert.copy_above"),
            ("Left", "vim.insert.left"),
            ("Right", "vim.insert.right"),
            ("Up", "vim.insert.up"),
            ("Down", "vim.insert.down"),
            ("Home", "vim.insert.start"),
            ("End", "vim.insert.end"),
            ("Insert", "vim.insert.toggle_replace"),
            ("Ctrl+g", "vim.insert.control"),
            ("Ctrl+r", "vim.insert.register"),
            ("Ctrl+x", "vim.insert.completion"),
            ("Ctrl+o", "vim.insert.once"),
            ("Ctrl+a", "vim.insert.repeat"),
            ("Ctrl+@ Ctrl+Space Ctrl+Shift+2", "vim.insert.repeat_exit"),
            ("Ctrl+n", "vim.insert.next"),
            ("Ctrl+p", "vim.insert.previous"),
            ("Ctrl+k", "vim.digraph"),
            ("Ctrl+6 Ctrl+^ Ctrl+Shift+6", "vim.insert.language"),
            ("Ctrl+]", "vim.insert.expand"),
        ],
    );
    bind(
        bindings,
        r#"vim.position == "input" && (mode == "command" || mode == "search")"#,
        &[
            ("Enter Ctrl+j Ctrl+m", "vim.prompt.submit"),
            ("Ctrl+f", "vim.prompt.history"),
            ("Tab Ctrl+i", "vim.prompt.complete"),
            ("Shift+Tab", "vim.prompt.complete_back"),
            ("Ctrl+e", "vim.prompt.finish"),
            ("Ctrl+p", "vim.prompt.older"),
            ("Ctrl+n", "vim.prompt.newer"),
            ("Up", "vim.prompt.previous"),
            ("Down", "vim.prompt.next"),
            ("PageUp", "vim.prompt.page_up"),
            ("PageDown", "vim.prompt.page_down"),
            ("Left", "vim.prompt.left"),
            ("Right", "vim.prompt.right"),
            ("Ctrl+Left Shift+Left", "vim.prompt.word_left"),
            ("Ctrl+Right Shift+Right", "vim.prompt.word_right"),
            ("Insert", "vim.prompt.toggle_replace"),
            ("Home Ctrl+b", "vim.prompt.start"),
            ("End", "vim.prompt.end"),
            ("Backspace Ctrl+h", "vim.prompt.backspace"),
            ("Delete", "vim.prompt.delete"),
            ("Ctrl+u", "vim.prompt.delete_start"),
            ("Ctrl+w", "vim.prompt.delete_word"),
            ("Ctrl+r", "vim.prompt.register"),
            ("Ctrl+k", "vim.prompt.digraph"),
            ("Ctrl+q Ctrl+Shift+q", "vim.prompt.literal"),
            ("Ctrl+6 Ctrl+^ Ctrl+Shift+6", "vim.prompt.language"),
            ("Ctrl+]", "vim.prompt.expand"),
        ],
    );
    bind(
        bindings,
        r#"vim.position == "input" && mode == "command""#,
        &[
            ("Ctrl+a", "vim.prompt.all"),
            ("Ctrl+d", "vim.prompt.list"),
            ("Ctrl+l", "vim.prompt.common"),
        ],
    );
    bind(
        bindings,
        r#"vim.position == "input" && mode == "search""#,
        &[
            ("Ctrl+g", "vim.prompt.search_next"),
            ("Ctrl+t", "vim.prompt.search_previous"),
            ("Ctrl+l", "vim.prompt.search_extend"),
        ],
    );
    bind(
        bindings,
        r#"mode == "normal" && vim.position == "command""#,
        &[
            ("i Insert", "vim.enter_insert"),
            ("a", "vim.append"),
            ("o", "vim.open_below"),
            ("O", "vim.open_above"),
            ("U", "vim.undo_line"),
        ],
    );
    bind(
        bindings,
        r#"vim.position == "command""#,
        &[
            ("I", "vim.insert_start"),
            ("A", "vim.append_end"),
            ("R", "vim.replace"),
            ("r", "vim.replace_char"),
            ("m", "vim.set_mark"),
            ("\"", "vim.select_register"),
            ("X", "vim.delete_previous"),
            ("s", "vim.substitute"),
            ("S", "vim.change_line"),
            ("D", "vim.delete_tail"),
            ("C", "vim.change_tail"),
            ("Y", "vim.yank_tail"),
            ("p", "vim.put_after"),
            ("P", "vim.put_before"),
            ("J", "vim.join"),
            ("~", "vim.toggle_case"),
            (".", "vim.repeat"),
            (":", "vim.open_ex"),
            ("*", "vim.search_word"),
            ("#", "vim.search_word_back"),
            ("&", "vim.repeat_substitution"),
            ("Ctrl+a", "vim.increment"),
            ("Ctrl+x", "vim.decrement"),
            ("Ctrl+o", "vim.jump_older"),
            ("Ctrl+i Tab", "vim.jump_newer"),
        ],
    );
    bind(
        bindings,
        r#"mode != "normal" && vim.position == "command""#,
        &[
            ("o", "vim.selection.switch_end"),
            ("O", "vim.selection.switch_corner"),
            ("u", "vim.selection.lowercase"),
            ("U", "vim.selection.uppercase"),
            ("Ctrl+g", "vim.selection.select"),
        ],
    );
    bind(
        bindings,
        r#"vim.position == "command" || vim.position == "input" || vim.position == "select""#,
        &[("Escape Ctrl+[ Ctrl+c", "vim.leave_mode")],
    );
    for (keys, command, condition) in [
        (
            r"Ctrl+\ e",
            "vim.prompt.replace_expression",
            r#"vim.enabled && vim.position == "input" && (mode == "command" || mode == "search")"#,
        ),
        (
            r"Ctrl+\ Ctrl+n",
            "vim.leave_mode",
            "vim.enabled && !vim.pending",
        ),
        (
            r"Ctrl+\ Ctrl+g",
            "vim.leave_mode",
            "vim.enabled && !vim.pending",
        ),
    ] {
        bindings.push(
            Binding::new(Layer::Profile, keys, command)
                .unwrap()
                .focus("editor")
                .when(condition)
                .unwrap(),
        );
    }
    bind(
        bindings,
        r#"vim.position == "command""#,
        &[
            ("x Delete", "vim.delete_char"),
            ("Q", "vim.macro.play"),
            ("@", "vim.macro.select"),
        ],
    );
    bind(
        bindings,
        r#"mode == "normal" && vim.position == "command" && !results.active"#,
        &[("q", "vim.macro.record")],
    );
    // Short repeated forms (gUU, gww, gcc, zyy) win over a movement of
    // the same name in that operator's continuation slot.
    for (key, operator) in [
        ("u", "vim.operator.lowercase"),
        ("U", "vim.operator.uppercase"),
        ("~", "vim.operator.swap_case"),
        ("?", "vim.operator.rot13"),
        ("q", "vim.operator.format"),
        ("w", "vim.operator.format_keep"),
        ("c", "vim.operator.comment"),
        ("@", "vim.operator.user"),
        ("y", "vim.operator.trim_yank"),
    ] {
        bind(
            bindings,
            &format!(r#"vim.position == "operator" && vim.operator == "{operator}""#),
            &[(key, operator)],
        );
    }
    bind(
        bindings,
        r#"vim.position == "g" && vim.operator != """#,
        &[("c", "vim.object.comment")],
    );
    bind(
        bindings,
        r#"vim.position == "command" || vim.position == "operator""#,
        &[
            ("d", "vim.operator.delete"),
            ("c", "vim.operator.change"),
            ("y", "vim.operator.yank"),
            (">", "vim.operator.indent"),
            ("<", "vim.operator.outdent"),
            ("=", "vim.operator.reindent"),
            ("!", "vim.operator.filter"),
            ("g", "vim.prefix.go"),
            ("z", "vim.prefix.view"),
            ("[", "vim.prefix.back"),
            ("]", "vim.prefix.forward"),
            ("h Left Backspace", "vim.motion.left"),
            ("l Right", "vim.motion.right"),
            ("k Up", "vim.motion.up"),
            ("j Down", "vim.motion.down"),
            ("w", "vim.motion.word_forward"),
            ("b", "vim.motion.word_backward"),
            ("e", "vim.motion.word_end"),
            ("W", "vim.motion.big_word_forward"),
            ("B", "vim.motion.big_word_backward"),
            ("E", "vim.motion.big_word_end"),
            ("0 Home", "vim.motion.line_start"),
            ("^", "vim.motion.first_nonblank"),
            ("$ End", "vim.motion.line_end"),
            ("G Ctrl+End", "vim.motion.last_line"),
            ("-", "vim.motion.previous_line"),
            ("+ Ctrl+m", "vim.motion.next_line"),
            ("Enter", "vim.motion.enter"),
            ("_", "vim.motion.count_line"),
            ("|", "vim.motion.column"),
            ("%", "vim.motion.match_pair"),
            (";", "vim.motion.repeat_find"),
            (",", "vim.motion.reverse_find"),
            ("(", "vim.motion.sentence_previous"),
            (")", "vim.motion.sentence_next"),
            ("{", "vim.motion.paragraph_previous"),
            ("}", "vim.motion.paragraph_next"),
            ("H", "vim.motion.screen_top"),
            ("M", "vim.motion.screen_middle"),
            ("L", "vim.motion.screen_bottom"),
            ("f", "vim.motion.find"),
            ("F", "vim.motion.find_back"),
            ("t", "vim.motion.till"),
            ("T", "vim.motion.till_back"),
            ("'", "vim.motion.mark_line"),
            ("`", "vim.motion.mark"),
            ("/", "vim.motion.search"),
            ("?", "vim.motion.search_back"),
            ("n", "vim.motion.search_next"),
            ("N", "vim.motion.search_previous"),
            ("v", "vim.selection.character"),
            ("V", "vim.selection.line"),
            ("Ctrl+v", "vim.selection.block"),
            ("Ctrl+Home", "vim.motion.first_line"),
            ("Shift+Left", "vim.motion.word_backward"),
            ("Shift+Right", "vim.motion.word_next_start"),
        ],
    );
    bind(
        bindings,
        r#"vim.position == "g""#,
        &[
            ("u", "vim.operator.lowercase"),
            ("U", "vim.operator.uppercase"),
            ("~", "vim.operator.swap_case"),
            ("?", "vim.operator.rot13"),
            ("q", "vim.operator.format"),
            ("w", "vim.operator.format_keep"),
            ("c", "vim.operator.comment"),
            ("@", "vim.operator.user"),
            ("g", "vim.motion.first_line"),
            ("_", "vim.motion.last_nonblank"),
            ("e", "vim.motion.previous_word_end"),
            ("E", "vim.motion.previous_big_word_end"),
            ("0 Home", "vim.motion.screen_start"),
            ("^", "vim.motion.screen_nonblank"),
            ("$", "vim.motion.screen_end"),
            ("j Down", "vim.motion.screen_down"),
            ("k Up", "vim.motion.screen_up"),
            ("m", "vim.motion.screen_midpoint"),
            ("M", "vim.motion.line_middle"),
            ("o", "vim.motion.byte"),
            ("'", "vim.motion.local_mark_line"),
            ("`", "vim.motion.local_mark"),
            ("n", "vim.motion.match_next"),
            ("N", "vim.motion.match_previous"),
            ("D", "vim.motion.global_declaration"),
            ("d", "vim.motion.local_declaration"),
            ("End", "vim.motion.screen_last_nonblank"),
        ],
    );
    bind(
        bindings,
        r#"vim.position == "z""#,
        &[
            ("f", "vim.operator.fold"),
            ("y", "vim.operator.trim_yank"),
            ("j", "vim.motion.fold_next"),
            ("k", "vim.motion.fold_previous"),
        ],
    );
    bind(
        bindings,
        r#"vim.position == "command""#,
        &[("Z", "vim.prefix.quit")],
    );
    bind(
        bindings,
        r#"vim.position == "operator" || (vim.position == "command" && mode != "normal")"#,
        &[("i", "vim.object.inner"), ("a", "vim.object.around")],
    );
    bind(
        bindings,
        r#"vim.position == "inner""#,
        &[
            ("w", "vim.object.inner_word"),
            ("W", "vim.object.inner_big_word"),
            ("p", "vim.object.inner_paragraph"),
            ("s", "vim.object.inner_sentence"),
            ("t", "vim.object.inner_tag"),
            ("\"", "vim.object.inner_double_quotes"),
            ("'", "vim.object.inner_single_quotes"),
            ("`", "vim.object.inner_backticks"),
            ("( ) b", "vim.object.inner_parentheses"),
            ("{ } B", "vim.object.inner_braces"),
            ("[ ]", "vim.object.inner_brackets"),
            ("< >", "vim.object.inner_angles"),
            ("n", "vim.object.inner_node"),
        ],
    );
    bind(
        bindings,
        r#"vim.position == "around""#,
        &[
            ("w", "vim.object.around_word"),
            ("W", "vim.object.around_big_word"),
            ("p", "vim.object.around_paragraph"),
            ("s", "vim.object.around_sentence"),
            ("t", "vim.object.around_tag"),
            ("\"", "vim.object.around_double_quotes"),
            ("'", "vim.object.around_single_quotes"),
            ("`", "vim.object.around_backticks"),
            ("( ) b", "vim.object.around_parentheses"),
            ("{ } B", "vim.object.around_braces"),
            ("[ ]", "vim.object.around_brackets"),
            ("< >", "vim.object.around_angles"),
            ("n", "vim.object.around_node"),
        ],
    );
    bind(
        bindings,
        r#"vim.position == "[""#,
        &[
            ("m", "vim.motion.previous_method"),
            ("M", "vim.motion.previous_method_end"),
            ("[", "vim.motion.previous_section"),
            ("]", "vim.motion.previous_section_end"),
            ("(", "vim.motion.open_parenthesis"),
            ("{", "vim.motion.open_brace"),
            ("/ *", "vim.motion.comment_start"),
            ("#", "vim.motion.directive_start"),
            ("'", "vim.motion.previous_mark_line"),
            ("`", "vim.motion.previous_mark"),
            ("s S", "vim.motion.previous_spelling"),
            ("z", "vim.motion.fold_start"),
        ],
    );
    bind(
        bindings,
        r#"vim.position == "]""#,
        &[
            ("m", "vim.motion.next_method"),
            ("M", "vim.motion.next_method_end"),
            ("]", "vim.motion.next_section"),
            ("[", "vim.motion.next_section_end"),
            (")", "vim.motion.close_parenthesis"),
            ("}", "vim.motion.close_brace"),
            ("/ *", "vim.motion.comment_end"),
            ("#", "vim.motion.directive_end"),
            ("'", "vim.motion.next_mark_line"),
            ("`", "vim.motion.next_mark"),
            ("s S", "vim.motion.next_spelling"),
            ("z", "vim.motion.fold_end"),
        ],
    );
    bind(
        bindings,
        r#"vim.position == "operator""#,
        &[
            ("Ctrl+h", "vim.motion.left"),
            ("Ctrl+j Ctrl+n", "vim.motion.down"),
            ("Ctrl+p", "vim.motion.up"),
            ("Space", "vim.motion.right"),
            ("Ctrl+Right", "vim.motion.word_next_start"),
            ("Ctrl+Left", "vim.motion.word_backward"),
        ],
    );
    bind(
        bindings,
        r#"vim.position == "z" && vim.operator == "vim.operator.fold""#,
        &[("F", "vim.operator.fold")],
    );
}
