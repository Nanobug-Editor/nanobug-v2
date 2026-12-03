//! Public syntax requests work without an editor document, project activation or language server.
use nanobug::plugins::session::{Options, Session};
use nanobug_plugin_sdk::{
    DocumentSnapshot,
    syntax::{SyntaxRequest, SyntaxStatus},
};

#[test]
fn markdown_is_available_to_host_callers_without_an_open_project() -> anyhow::Result<()> {
    let temp = tempfile::tempdir()?;
    let options = Options::take(
        &mut vec![
            "--plugin-profile".into(),
            temp.path().join("profile").into_os_string(),
        ],
        temp.path(),
    )?;
    let (session, _) = Session::start(options);
    let (reply, result) = async_channel::bounded(1);
    session.highlight_syntax(
        None,
        SyntaxRequest {
            document: DocumentSnapshot {
                path: Some("README.md".into()),
                opening: 7,
                revision: 3,
                text: "# 中文标题\n\n**bold**".into(),
            },
            filetype: None,
        },
        reply,
    )?;
    let result = result.recv_blocking()?;
    assert_eq!(result.status, SyntaxStatus::Ready);
    assert_eq!((result.opening, result.revision), (7, 3));
    assert_eq!(result.provider.as_deref(), Some("builtin:markdown"));
    assert!(
        result
            .highlights
            .iter()
            .any(|span| span.kind == nanobug_plugin_sdk::language::SyntaxKind::MarkupHeading)
    );
    // Explicit types support unnamed buffers, and changed text cannot reuse caller IDs alone.
    let (reply, receiver) = async_channel::bounded(1);
    session.highlight_syntax(
        None,
        SyntaxRequest {
            document: DocumentSnapshot {
                path: None,
                opening: 7,
                revision: 3,
                text: format!("{}\n# Tail heading\n", "ordinary words\n".repeat(12000)),
            },
            filetype: Some("markdown".into()),
        },
        reply,
    )?;
    let large = receiver.recv_blocking()?;
    assert_eq!(large.status, SyntaxStatus::Ready);
    assert!(
        large
            .highlights
            .iter()
            .any(|span| span.range.start > 120 * 1024)
    );

    let (reply, receiver) = async_channel::bounded(1);
    session.highlight_syntax(
        None,
        SyntaxRequest {
            document: DocumentSnapshot {
                path: Some("no-provider.unknown-type".into()),
                opening: 8,
                revision: 0,
                text: "hello".into(),
            },
            filetype: None,
        },
        reply,
    )?;
    assert_eq!(receiver.recv_blocking()?.status, SyntaxStatus::Unavailable);
    Ok(())
}
