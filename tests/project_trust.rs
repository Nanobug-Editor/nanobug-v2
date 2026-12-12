//! Project-wide trust is exercised through the editor-facing session, including a fresh process state.
use anyhow::{Result, ensure};
use nanobug::plugins::session::{Action, Options, Project, Session, TrustChoice, View};
use std::{
    path::Path,
    sync::Arc,
    time::{Duration, Instant},
};

/// Open an isolated session using `profile`, with native plugins disabled for policy-only checks.
fn start(profile: &Path) -> Result<Session> {
    let options = Options::take(
        &mut vec![
            "--no-plugins".into(),
            "--plugin-profile".into(),
            profile.into(),
        ],
        profile.parent().unwrap(),
    )?;
    Ok(Session::start(options).0)
}

/// Wait for the asynchronous session to publish a view satisfying `ready`, with a bounded deadline.
fn wait(session: &Session, ready: impl Fn(&View) -> bool) -> Result<Arc<View>> {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let view = session.view();
        if ready(&view) {
            return Ok(view);
        }
        ensure!(
            Instant::now() < deadline,
            "session did not publish expected trust state: {}",
            view.message
        );
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// Publish `root` as an open project with stable caller-selected `id` and no document.
fn project(id: u64, root: &Path) -> Project {
    Project {
        id,
        root: root.into(),
        document: None,
        open_documents: Vec::new(),
    }
}

#[test]
fn project_trust_survives_restart_and_equivalent_root_spelling() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path().join("project");
    std::fs::create_dir_all(root.join("child"))?;
    let profile = temp.path().join("profile");
    let session = start(&profile)?;
    session.projects(Some(1), vec![project(1, &root)]);
    session.send(Action::SetProjectExecution(1, true))?;
    wait(&session, |view| {
        view.project_execution.get(&1) == Some(&true)
    })?;
    drop(session);

    let reopened = start(&profile)?;
    reopened.projects(Some(2), vec![project(2, &root.join("child").join(".."))]);
    wait(&reopened, |view| {
        view.project_execution.get(&2) == Some(&true)
    })?;
    Ok(())
}

/// Persist the explicit user `choice` for `project` and observe the supervisor acknowledgement.
fn choose(session: &Session, project: u64, choice: TrustChoice) -> Result<()> {
    let (reply, result) = async_channel::bounded(1);
    session.send(Action::SetProjectTrust {
        project,
        choice,
        reply,
    })?;
    result.recv_blocking()?.map_err(anyhow::Error::msg)
}

#[test]
fn directory_trust_covers_siblings_but_keeps_explicit_restrictions_and_can_be_revoked() -> Result<()>
{
    let temp = tempfile::tempdir()?;
    let parent = temp.path().join("development");
    let first = parent.join("first");
    let second = parent.join("nested/second");
    let outside = temp.path().join("development-other");
    for root in [&first, &second, &outside] {
        std::fs::create_dir_all(root)?;
    }
    let profile = temp.path().join("profile");
    let session = start(&profile)?;
    session.projects(
        Some(1),
        vec![
            project(1, &first),
            project(2, &second),
            project(3, &outside),
        ],
    );
    choose(&session, 1, TrustChoice::ParentDirectory)?;
    wait(&session, |view| {
        view.project_execution.get(&1) == Some(&true)
            && view.project_execution.get(&2) == Some(&true)
    })?;
    assert_ne!(session.view().project_execution.get(&3), Some(&true));
    choose(&session, 2, TrustChoice::Restricted)?;
    wait(&session, |view| {
        view.project_execution.get(&2) == Some(&false)
    })?;
    drop(session);

    let session = start(&profile)?;
    session.projects(Some(10), vec![project(10, &first), project(20, &second)]);
    wait(&session, |view| {
        view.project_execution.get(&10) == Some(&true)
            && view.project_execution.get(&20) == Some(&false)
    })?;
    choose(&session, 10, TrustChoice::RemoveTrustedDirectory)?;
    wait(&session, |view| {
        view.project_execution.get(&10) != Some(&true)
            && view.project_execution.get(&20) == Some(&false)
    })?;
    Ok(())
}

#[test]
fn parent_grant_preserves_overrides_and_restoring_inheritance_is_explicit() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let first = temp.path().join("dev/first");
    let second = temp.path().join("dev/second");
    std::fs::create_dir_all(&first)?;
    std::fs::create_dir_all(&second)?;
    let session = start(&temp.path().join("profile"))?;
    session.projects(Some(1), vec![project(1, &first), project(2, &second)]);
    choose(&session, 1, TrustChoice::Restricted)?;
    choose(&session, 1, TrustChoice::ParentDirectory)?;
    let view = wait(&session, |v| v.project_execution.get(&2) == Some(&true))?;
    assert!(view.project_trust[&1].explicit);
    assert!(!view.project_trust[&1].trusted);
    assert!(!view.project_trust[&2].explicit);
    let old = view.project_trust[&1].clone();
    choose(&session, 1, TrustChoice::InheritDirectory)?;
    let view = wait(&session, |v| v.project_execution.get(&1) == Some(&true))?;
    assert!(!view.project_trust[&1].explicit);
    // A stale confirmation must never revoke an updated directory rule.
    let (reply, result) = async_channel::bounded(1);
    session.send(Action::ConfirmProjectTrust {
        project: 1,
        expected: Box::new(old),
        choice: TrustChoice::RemoveTrustedDirectory,
        reply,
    })?;
    assert!(result.recv_blocking()?.is_err());
    choose(&session, 2, TrustChoice::Project)?;
    choose(&session, 1, TrustChoice::RemoveTrustedDirectory)?;
    let view = wait(&session, |v| !v.project_trust[&1].decided)?;
    assert!(view.project_trust[&2].trusted && view.project_trust[&2].explicit);
    assert!(choose(&session, 1, TrustChoice::InheritDirectory).is_err());
    Ok(())
}

#[test]
fn deleted_rules_cannot_return_when_a_different_project_saves() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let first = temp.path().join("first");
    let second = temp.path().join("second");
    std::fs::create_dir_all(&first)?;
    std::fs::create_dir_all(&second)?;
    let profile = temp.path().join("profile");
    let session = start(&profile)?;
    session.projects(Some(1), vec![project(1, &first), project(2, &second)]);
    choose(&session, 1, TrustChoice::Project)?;
    wait(&session, |v| v.project_execution.get(&1) == Some(&true))?;
    std::fs::remove_file(profile.join("project-trust.json"))?;
    choose(&session, 2, TrustChoice::Restricted)?;
    let view = wait(&session, |v| v.project_execution.get(&2) == Some(&false))?;
    assert!(!view.project_trust[&1].decided);
    Ok(())
}

#[test]
fn revoking_nested_directory_falls_back_to_the_displayed_outer_rule() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let outer = temp.path().join("dev");
    let first = outer.join("root");
    let second = outer.join("nested/project");
    std::fs::create_dir_all(&first)?;
    std::fs::create_dir_all(&second)?;
    let session = start(&temp.path().join("profile"))?;
    session.projects(Some(1), vec![project(1, &first), project(2, &second)]);
    choose(&session, 2, TrustChoice::ParentDirectory)?;
    choose(&session, 1, TrustChoice::ParentDirectory)?;
    let view = wait(&session, |v| {
        v.project_trust
            .get(&2)
            .is_some_and(|p| p.outer_directory.is_some())
    })?;
    assert_eq!(
        view.project_trust[&2].outer_directory,
        Some(outer.canonicalize()?)
    );
    choose(&session, 2, TrustChoice::RemoveTrustedDirectory)?;
    let view = wait(&session, |v| v.project_trust[&2].outer_directory.is_none())?;
    assert!(view.project_trust[&2].trusted);
    assert_eq!(
        view.project_trust[&2].trusted_directory,
        Some(outer.canonicalize()?)
    );
    Ok(())
}

#[test]
fn first_execution_requests_one_project_decision_and_remembers_restricted_mode() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path().join("project");
    std::fs::create_dir(&root)?;
    let profile = temp.path().join("profile");
    let session = start(&profile)?;
    session.projects(Some(1), vec![project(1, &root)]);
    wait(&session, |view| view.project_trust.contains_key(&1))?;
    assert!(session.view().trust_requests.is_empty());
    session.send(Action::RequestProjectTrust(1))?;
    session.send(Action::RequestProjectTrust(1))?;
    wait(&session, |view| view.trust_requests.contains(&1))?;
    assert_eq!(session.view().trust_requests.len(), 1);
    choose(&session, 1, TrustChoice::Restricted)?;
    wait(&session, |view| {
        view.trust_requests.is_empty() && view.project_execution.get(&1) == Some(&false)
    })?;
    drop(session);
    let session = start(&profile)?;
    session.projects(Some(2), vec![project(2, &root)]);
    session.send(Action::RequestProjectTrust(2))?;
    wait(&session, |view| {
        view.project_execution.get(&2) == Some(&false)
    })?;
    assert!(session.view().trust_requests.is_empty());
    Ok(())
}

#[test]
fn legacy_execution_choices_migrate_when_their_project_is_first_identified() -> Result<()> {
    use sha2::{Digest, Sha256};
    let temp = tempfile::tempdir()?;
    let root = temp.path().join("project");
    std::fs::create_dir_all(root.join("child"))?;
    let profile = temp.path().join("profile");
    std::fs::create_dir(&profile)?;
    let key = format!("{:x}", Sha256::digest(root.as_os_str().as_encoded_bytes()));
    std::fs::write(
        profile.join("execution.json"),
        serde_json::to_vec(&std::collections::BTreeMap::from([(key, true)]))?,
    )?;
    let session = start(&profile)?;
    session.projects(Some(1), vec![project(1, &root)]);
    wait(&session, |view| {
        view.project_execution.get(&1) == Some(&true)
    })?;
    drop(session);
    let session = start(&profile)?;
    session.projects(Some(2), vec![project(2, &root.join("child/.."))]);
    wait(&session, |view| {
        view.project_execution.get(&2) == Some(&true)
    })?;
    Ok(())
}

#[test]
fn trust_revocation_reaches_other_open_windows_using_the_same_profile() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path().join("project");
    std::fs::create_dir(&root)?;
    let profile = temp.path().join("profile");
    let first = start(&profile)?;
    first.projects(Some(1), vec![project(1, &root)]);
    choose(&first, 1, TrustChoice::Project)?;
    let second = start(&profile)?;
    second.projects(Some(2), vec![project(2, &root)]);
    wait(&second, |view| {
        view.project_execution.get(&2) == Some(&true)
    })?;
    choose(&second, 2, TrustChoice::Restricted)?;
    wait(&first, |view| {
        view.project_execution.get(&1) == Some(&false)
    })?;
    Ok(())
}

#[test]
fn damaged_local_trust_is_not_overwritten_or_granted_by_project_files() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path().join("project");
    let profile = temp.path().join("profile");
    std::fs::create_dir_all(root.join(".nb"))?;
    std::fs::create_dir(&profile)?;
    let forged = serde_json::json!({"projects": {root.canonicalize()?.to_string_lossy(): true}});
    std::fs::write(
        root.join(".nb/project-trust.json"),
        serde_json::to_vec(&forged)?,
    )?;
    let session = start(&profile)?;
    session.projects(Some(1), vec![project(1, &root)]);
    wait(&session, |view| view.project_trust.contains_key(&1))?;
    assert_ne!(session.view().project_execution.get(&1), Some(&true));
    drop(session);

    std::fs::write(profile.join("project-trust.json"), b"invalid trust state")?;
    let session = start(&profile)?;
    session.projects(Some(1), vec![project(1, &root)]);
    let view = wait(&session, |view| {
        view.project_execution.get(&1) == Some(&false)
    })?;
    let prefix = nanobug::i18n::format("plugin_feedback.read_trust", &[("error", &"")]);
    assert!(
        view.message.starts_with(&prefix) && view.message.len() > prefix.len(),
        "Trust load failures must reach host notifications: {}",
        view.message
    );
    assert!(choose(&session, 1, TrustChoice::Project).is_err());
    assert_eq!(
        std::fs::read(profile.join("project-trust.json"))?,
        b"invalid trust state"
    );
    Ok(())
}
