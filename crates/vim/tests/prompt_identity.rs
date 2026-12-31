//! A single host gesture may enter a different view before cancellation.
use nanobug_document::Document;
use nanobug_vim::{Action, MacroFrame, MacroInput, Mode, Register, Vim};

fn navigation(vim: &mut Vim, register: &mut Register) -> MacroFrame {
    vim.text("qa", register);
    vim.record_macro_sequence(
        [
            MacroInput::Key("F8".into(), None),
            MacroInput::CancelControl,
        ],
        register,
    );
    vim.key("q", register);
    vim.take_macro_frame(Some('a'), register).unwrap()
}

fn open_nested_search(vim: &mut Vim, register: &mut Register) {
    vim.text("d/m", register);
    assert_eq!(vim.mode, Mode::Search);
    assert_eq!(vim.doc.cursor, 2);
    open_expression(vim, register);
}

fn open_expression(vim: &mut Vim, register: &mut Register) {
    vim.key("Ctrl+r", register);
    vim.text("=1", register);
    assert_eq!(vim.prompt(), '=');
    assert_eq!(vim.command, "1");
}

fn cancel(mut frame: MacroFrame, vim: &mut Vim, register: &mut Register) {
    assert!(matches!(
        frame.next_input(vim),
        Some(MacroInput::CancelControl)
    ));
    assert_eq!(frame.cancel_command(vim, register), Action::None);
}

fn submit_original_search(vim: &mut Vim, register: &mut Register) {
    assert_eq!(vim.mode, Mode::Command);
    assert_eq!(vim.prompt(), '=');
    assert_eq!(vim.command, "1");
    vim.key("Escape", register);
    assert_eq!(vim.command, "m");
    vim.key("Enter", register);
    assert_eq!(vim.doc.text, "md");
}

#[test]
fn cancellation_in_a_sibling_view_closes_its_expression_and_operator_search() {
    let mut source =
        Vim::new(Document::from_file_bytes("shared.txt".into(), b"abmd".to_vec()).unwrap());
    let mut sibling = Vim::new(source.doc.shared_view());
    let mut register = Register::default();
    let mut frame = navigation(&mut source, &mut register);
    open_nested_search(&mut source, &mut register);
    assert!(matches!(
        frame.next_input(&mut source),
        Some(MacroInput::Key(..))
    ));
    open_nested_search(&mut sibling, &mut register);
    cancel(frame, &mut sibling, &mut register);
    assert_eq!(sibling.mode, Mode::Normal);
    assert_eq!(sibling.doc.cursor, 0);
    assert_eq!(sibling.doc.text, "abmd");
    submit_original_search(&mut source, &mut register);
}

#[test]
fn navigation_back_to_an_existing_prompt_preserves_its_expression_and_search() {
    let mut source = Vim::new(Document::new("abmd"));
    let mut restored = Vim::new(source.doc.shared_view());
    let mut register = Register::default();
    let mut frame = navigation(&mut source, &mut register);
    open_nested_search(&mut restored, &mut register);
    assert!(matches!(
        frame.next_input(&mut source),
        Some(MacroInput::Key(..))
    ));
    cancel(frame, &mut restored, &mut register);
    submit_original_search(&mut restored, &mut register);
}

#[test]
fn cancellation_only_closes_the_expression_opened_in_a_restored_search() {
    let mut source = Vim::new(Document::new("abmd"));
    let mut restored = Vim::new(source.doc.shared_view());
    let mut register = Register::default();
    let mut frame = navigation(&mut source, &mut register);
    restored.text("d/m", &mut register);
    assert!(matches!(
        frame.next_input(&mut source),
        Some(MacroInput::Key(..))
    ));
    open_expression(&mut restored, &mut register);
    cancel(frame, &mut restored, &mut register);
    assert_eq!(restored.mode, Mode::Search);
    assert_eq!(restored.command, "m");
    assert_eq!(restored.doc.cursor, 2);
    restored.key("Enter", &mut register);
    assert_eq!(restored.doc.text, "md");
}

#[test]
fn resetting_the_view_does_not_revive_a_cancelled_prompt() {
    let mut vim = Vim::new(Document::new("abmd"));
    let mut register = Register::default();
    let mut frame = navigation(&mut vim, &mut register);
    open_nested_search(&mut vim, &mut register);
    assert!(matches!(
        frame.next_input(&mut vim),
        Some(MacroInput::Key(..))
    ));
    vim.set_vim_enabled(false, &mut register);
    vim.set_vim_enabled(true, &mut register);
    vim.key("0", &mut register);
    open_nested_search(&mut vim, &mut register);
    cancel(frame, &mut vim, &mut register);
    assert_eq!(vim.mode, Mode::Normal);
    assert_eq!(vim.doc.cursor, 0);
    assert_eq!(vim.doc.text, "abmd");
}
