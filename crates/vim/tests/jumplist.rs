//! A jump that requires a buffer switch must remain available to the window.
use nanobug_document::Document;
use nanobug_vim::{Action, JumpHistory, JumpNeedsHost, Register, Vim};

#[test]
fn cross_buffer_jump_can_be_retried_without_losing_the_return_position() {
    let history = JumpHistory::default();
    let mut first = Vim::new(Document::new("first"));
    first.set_jump_history(history.clone());
    first.set_cursor(2);
    first.record_jump();

    let mut second = Vim::new(Document::new("second"));
    second.set_jump_history(history.clone());
    second.set_cursor(3);
    let Action::JumpHistory { forward, count } = second.key("Ctrl+o", &mut Register::default())
    else {
        panic!("cross-buffer jump should request host resolution");
    };
    assert_eq!((forward, count), (false, 1));
    assert_eq!(second.doc.cursor, 3);

    let backward = history.visit(&second.doc, forward, count, |entry| {
        if entry.opening != first.doc.opening {
            return Err(JumpNeedsHost);
        }
        Ok(Some(entry.offset(&first.doc)))
    });
    assert_eq!(backward, Ok(Some(2)));
    let returning = history.visit(&first.doc, true, 1, |entry| {
        assert_eq!(entry.opening, second.doc.opening);
        Ok(Some(entry.offset(&second.doc)))
    });
    assert_eq!(returning, Ok(Some(3)));
}
