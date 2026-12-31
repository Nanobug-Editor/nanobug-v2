//! Programmatic ZIP installs use the same supervisor and package checks as interactive installs.

use super::*;
use nanobug::plugins::session::ZipInstallResult;

/// Wait for the public batch receipt without allowing a missing callback to hang the suite.
fn receipt(receiver: async_channel::Receiver<Vec<ZipInstallResult>>) -> Vec<ZipInstallResult> {
    let until = Instant::now() + Duration::from_secs(30);
    loop {
        match receiver.try_recv() {
            Ok(result) => return result,
            Err(async_channel::TryRecvError::Empty) if Instant::now() < until => {
                std::thread::sleep(Duration::from_millis(10));
            }
            other => panic!("ZIP batch did not complete: {other:?}"),
        }
    }
}

/// Consecutive batches keep their order, continue after rejection, and preserve prior user choices.
#[test]
fn direct_zip_batches_queue_without_losing_packages_or_picker_state() -> anyhow::Result<()> {
    let temp = tempfile::tempdir()?;
    let profile = temp.path().join("profile");
    let archive = temp.path().join("中文 插件.zip");
    let upgrade = temp.path().join("upgrade.zip");
    let invalid = temp.path().join("invalid.zip");
    bundle(&archive, "^0.1.0", "return true;", false, "1.0.0", false);
    bundle(&upgrade, "^0.1.0", "return true;", false, "1.1.0", false);
    fs::write(&invalid, "not a ZIP")?;
    let original = fs::read(&archive)?;
    let editor = session(&profile, false);
    editor.send(Action::InspectChosenZip(archive.clone()))?;
    let initial_review = wait(&editor, |view| view.review.is_some());
    let remembered = initial_review.local_zip_directory.clone();

    let busy = receipt(editor.install_zips(vec![upgrade.clone()])?);
    assert_eq!(
        busy[0].result.as_ref().unwrap_err(),
        i18n::text("plugin_feedback.installer_finish_first")
    );
    assert_eq!(
        editor.view().review.as_ref().unwrap().token,
        initial_review.review.as_ref().unwrap().token
    );
    editor.send(Action::Approve(
        initial_review.review.as_ref().unwrap().token,
    ))?;
    let installed = wait(&editor, |view| {
        view.installed.len() == 1 && !view.installing
    });
    let namespace = installed.installed[0]
        .release
        .manifest
        .identity()
        .namespace();
    editor.send(Action::SetEnabled(namespace, false))?;
    wait(&editor, |view| !view.installed[0].enabled);

    let first = editor.install_zips(vec![invalid.clone(), upgrade.clone()])?;
    let second = editor.install_zips(vec![upgrade.clone(), archive.clone()])?;
    // Interactive cancellation and a new picker inspection cannot steal a direct batch's slot.
    editor.send(Action::CancelInstall)?;
    editor.send(Action::InspectZip(archive.clone()))?;
    let first = receipt(first);
    let second = receipt(second);
    assert_eq!(
        first.iter().map(|item| &item.path).collect::<Vec<_>>(),
        [&invalid, &upgrade]
    );
    assert!(first[0].result.is_err());
    let upgraded = first[1].result.as_ref().unwrap();
    assert_eq!(upgraded.release.manifest.version.to_string(), "1.1.0");
    assert!(!upgraded.enabled);
    assert!(upgraded.grants.contains(&Permission::ReadProject));
    assert_eq!(
        upgraded
            .previous
            .as_ref()
            .unwrap()
            .release
            .manifest
            .version
            .to_string(),
        "1.0.0"
    );
    assert_eq!(second.len(), 2);
    assert_eq!(
        second[0]
            .result
            .as_ref()
            .unwrap()
            .release
            .manifest
            .version
            .to_string(),
        "1.1.0"
    );
    assert_eq!(
        second[1]
            .result
            .as_ref()
            .unwrap()
            .release
            .manifest
            .version
            .to_string(),
        "1.0.0"
    );
    let final_view = wait(&editor, |view| {
        !view.installing && view.installed[0].release.manifest.version.to_string() == "1.0.0"
    });
    assert!(final_view.review.is_none());
    assert!(!final_view.installed[0].enabled);
    assert_eq!(final_view.local_zip_directory, remembered);
    assert_eq!(fs::read(&archive)?, original);
    Ok(())
}

/// Direct installation rejects invalid rules and incompatible packages before publishing a replacement.
#[test]
fn direct_zip_validation_keeps_the_working_release() -> anyhow::Result<()> {
    let temp = tempfile::tempdir()?;
    let profile = temp.path().join("profile");
    let editor = session(&profile, false);
    let initial = temp.path().join("initial.zip");
    bundle(&initial, "^0.1.0", "return true;", false, "1.0.0", false);
    let before = receipt(editor.install_zips(vec![initial])?)
        .remove(0)
        .result
        .unwrap();
    let bad_rule = temp.path().join("bad-rule.zip");
    bundle(&bad_rule, "^0.1.0", "return (", false, "2.0.0", false);
    let incompatible = temp.path().join("incompatible.zip");
    bundle(
        &incompatible,
        ">=999.0.0",
        "return true;",
        false,
        "3.0.0",
        false,
    );
    let result = receipt(editor.install_zips(vec![bad_rule, incompatible])?);
    assert!(result.iter().all(|item| item.result.is_err()));
    let view = wait(&editor, |view| !view.installing);
    assert_eq!(view.installed.len(), 1);
    assert_eq!(view.installed[0].release.digest, before.release.digest);
    assert!(view.review.is_none());
    Ok(())
}
