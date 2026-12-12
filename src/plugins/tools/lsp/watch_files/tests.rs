use super::*;

#[test]
fn watches_filter_kind_path_and_unregistration_without_touching_overlays() -> Result<()> {
    let root = tempfile::tempdir()?;
    let (sender, receiver) = mpsc::sync_channel(12);
    let mut client = Client::new(
        Server::RustAnalyzer,
        sender,
        json!([{"uri":file_uri(root.path()).unwrap()}]),
        Value::Null,
    );
    client.register_files("client/registerCapability", &json!({"registrations":[{"id":"configs","method":"workspace/didChangeWatchedFiles","registerOptions":{"watchers":[{"globPattern":"**/Cargo.toml","kind":2}]}}]}), &|_| {})?;
    let shared = Shared::default();
    shared.lock().unwrap().changes = vec![
        ScopeChange {
            path: root.path().join("Cargo.toml"),
            kind: ScopeChangeKind::Changed,
        },
        ScopeChange {
            path: root.path().join("src/lib.rs"),
            kind: ScopeChangeKind::Changed,
        },
        ScopeChange {
            path: root.path().join("sub/Cargo.toml"),
            kind: ScopeChangeKind::Removed,
        },
    ];
    client.forward_files(&shared, &|_| {})?;
    let sent = receiver.try_recv()?;
    assert_eq!(sent["method"], "workspace/didChangeWatchedFiles");
    assert_eq!(sent["params"]["changes"].as_array().unwrap().len(), 1);
    assert!(client.documents.is_empty());
    client.register_files(
        "client/unregisterCapability",
        &json!({"unregisterations":[{"id":"configs","method":"workspace/didChangeWatchedFiles"}]}),
        &|_| {},
    )?;
    shared.lock().unwrap().changes.push(ScopeChange {
        path: root.path().join("Cargo.toml"),
        kind: ScopeChangeKind::Changed,
    });
    client.forward_files(&shared, &|_| {})?;
    assert!(receiver.try_recv().is_err());
    assert!(client.file_registrations.is_empty());
    Ok(())
}
