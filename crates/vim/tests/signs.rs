//! Line-oriented Vim commands must preserve the identity of signs in every document view.
use nanobug_document::{Document, SignPlacement};
use nanobug_vim::{Register, Vim};

fn sign(id: u64, row: usize) -> SignPlacement {
    SignPlacement {
        id,
        group: String::new(),
        name: "Test".into(),
        row,
        priority: 10,
    }
}

/// Preserve signs on moved lines and delete a sign with the last line without a final LF.
#[test]
fn sign_rows_preserve_move_identity_and_delete_at_eof() {
    let doc = Document::new("one\ntwo\nthree");
    let peer = doc.shared_view();
    let mut vim = Vim::new(doc);
    let mut register = Register::default();
    assert!(vim.doc.place_sign(sign(1, 1)));
    assert!(vim.doc.place_sign(sign(2, 2)));
    vim.execute_ex_line("2move 3", &mut register);
    assert_eq!(vim.doc.text, "one\nthree\ntwo");
    assert_eq!(peer.signs(), [sign(2, 1), sign(1, 2)]);
    vim.execute_ex_line("3delete", &mut register);
    assert_eq!(vim.doc.text, "one\nthree");
    assert_eq!(peer.signs(), [sign(2, 1)]);
    vim.doc.undo(false);
    assert_eq!(vim.doc.text, "one\nthree\ntwo");
    assert_eq!(peer.signs(), [sign(2, 1)]);
}
